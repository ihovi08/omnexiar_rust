//! Contracts, part 1 (src/app/(app)/contracts/page.tsx and [id]/page.tsx; components/contracts/Folders.tsx,
//! ContractActions.tsx, ContractBanners.tsx, DocumentBody.tsx). Figma: Contracts — Folders; contract detail
//! 2481:18680 sent · 18899 declined · 19131 voided · 2029:1980 completed / scope warning.
//! The editor and change requests are in contract_editor.rs, templates in contract_templates.rs, bulk send in
//! contract_bulk.rs, branding uploads in contract_branding.rs, the public Verify page in verify.rs and the signing page in sign.rs.
use crate::{api, projects::Modal, ui::{self, fill, lucide, Confirm, Prompt, Svg}};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::{use_navigate, use_params_map, use_query_map};
use serde_json::{json, Value};
use std::collections::HashSet;
use wasm_bindgen::{JsCast, JsValue};

fn s(v: &Value, k: &str) -> String { v[k].as_str().unwrap_or_default().to_string() }
fn b(v: &Value, k: &str) -> bool { v[k].as_bool().unwrap_or(false) }
fn n(v: &Value, k: &str) -> u64 { v[k].as_u64().unwrap_or(0) }
fn arr(v: &Value, k: &str) -> Vec<Value> { v[k].as_array().cloned().unwrap_or_default() }
fn enc(s: &str) -> String { js_sys::encode_uri_component(s).as_string().unwrap_or_default() }
fn js_get(o: &JsValue, k: &str) -> JsValue { js_sys::Reflect::get(o, &JsValue::from_str(k)).unwrap_or(JsValue::UNDEFINED) }
fn copy_text(text: &str) -> bool {
    let nav = js_get(&window().into(), "navigator");
    let clip = js_get(&nav, "clipboard");
    match js_get(&clip, "writeText").dyn_into::<js_sys::Function>() { Ok(f) => f.call1(&clip, &JsValue::from_str(text)).is_ok(), Err(_) => false }
}

/// Lucide icons used only here (lucide-react 1.78 shapes).
mod lc {
    pub const FOLDER: &str = r#"<path d="M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z"/>"#;
    pub const FOLDER_OPEN: &str = r#"<path d="m6 14 1.5-2.9A2 2 0 0 1 9.24 10H20a2 2 0 0 1 1.94 2.5l-1.54 6a2 2 0 0 1-1.95 1.5H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h3.9a2 2 0 0 1 1.69.9l.81 1.2a2 2 0 0 0 1.67.9H18a2 2 0 0 1 2 2v2"/>"#;
    pub const FOLDER_PLUS: &str = r#"<path d="M12 10v6"/><path d="M9 13h6"/><path d="M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z"/>"#;
    pub const FOLDER_INPUT: &str = r#"<path d="M2 9V5a2 2 0 0 1 2-2h3.9a2 2 0 0 1 1.69.9l.81 1.2a2 2 0 0 0 1.67.9H20a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2v-1"/><path d="M2 13h10"/><path d="m9 16 3-3-3-3"/>"#;
    pub const LAYERS: &str = r#"<path d="M12.83 2.18a2 2 0 0 0-1.66 0L2.6 6.08a1 1 0 0 0 0 1.83l8.58 3.91a2 2 0 0 0 1.66 0l8.58-3.9a1 1 0 0 0 0-1.83z"/><path d="M2 12a1 1 0 0 0 .58.91l8.6 3.91a2 2 0 0 0 1.65 0l8.58-3.9A1 1 0 0 0 22 12"/><path d="M2 17a1 1 0 0 0 .58.91l8.6 3.91a2 2 0 0 0 1.65 0l8.58-3.9A1 1 0 0 0 22 17"/>"#;
    pub const INBOX: &str = r#"<polyline points="22 12 16 12 14 15 10 15 8 12 2 12"/><path d="M5.45 5.11 2 12v6a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-6l-3.45-6.89A2 2 0 0 0 16.76 4H7.24a2 2 0 0 0-1.79 1.11z"/>"#;
    pub const BADGE_CHECK: &str = r#"<path d="M3.85 8.62a4 4 0 0 1 4.78-4.77 4 4 0 0 1 6.74 0 4 4 0 0 1 4.78 4.78 4 4 0 0 1 0 6.74 4 4 0 0 1-4.77 4.78 4 4 0 0 1-6.75 0 4 4 0 0 1-4.78-4.77 4 4 0 0 1 0-6.76Z"/><path d="m16 9-5.5 5.5L8 12"/>"#;
    pub const FILE_CHECK: &str = r#"<path d="M6 22a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h8a2.4 2.4 0 0 1 1.704.706l3.588 3.588A2.4 2.4 0 0 1 20 8v12a2 2 0 0 1-2 2z"/><path d="M14 2v5a1 1 0 0 0 1 1h5"/><path d="m9 15 2 2 4-4"/>"#;
    pub const LINK_2: &str = r#"<path d="M9 17H7A5 5 0 0 1 7 7h2"/><path d="M15 7h2a5 5 0 1 1 0 10h-2"/><line x1="8" x2="16" y1="12" y2="12"/>"#;
    pub const BELL: &str = r#"<path d="M10.268 21a2 2 0 0 0 3.464 0"/><path d="M3.262 15.326A1 1 0 0 0 4 17h16a1 1 0 0 0 .74-1.673C19.41 13.956 18 12.499 18 8A6 6 0 0 0 6 8c0 4.499-1.411 5.956-2.738 7.326"/>"#;
    pub const EYE: &str = r#"<path d="M2.062 12.348a1 1 0 0 1 0-.696 10.75 10.75 0 0 1 19.876 0 1 1 0 0 1 0 .696 10.75 10.75 0 0 1-19.876 0"/><circle cx="12" cy="12" r="3"/>"#;
    pub const SEND: &str = r#"<path d="M14.536 21.686a.5.5 0 0 0 .937-.024l6.5-19a.496.496 0 0 0-.635-.635l-19 6.5a.5.5 0 0 0-.024.937l7.93 3.18a2 2 0 0 1 1.112 1.11z"/><path d="m21.854 2.147-10.94 10.939"/>"#;
}
/// SignatureFill (src/components/ui/fill-icons.tsx).
const SIGNATURE_FILL: (&str, &str) = ("0 0 16 16", "M5.01875 7.51625C4.93607 7.03507 4.95095 6.54219 5.0625 6.06687C5.2075 5.4375 5.49312 5 5.75625 5C5.91687 5 5.94 5.04187 5.95125 5.0625C6.00625 5.16313 6.20125 5.74562 5.16187 7.97C5.09435 7.82573 5.04622 7.67315 5.01875 7.51625ZM14.5 3.5V12.5C14.5 12.7652 14.3946 13.0196 14.2071 13.2071C14.0196 13.3946 13.7652 13.5 13.5 13.5H2.5C2.23478 13.5 1.98043 13.3946 1.79289 13.2071C1.60536 13.0196 1.5 12.7652 1.5 12.5V3.5C1.5 3.23478 1.60536 2.98043 1.79289 2.79289C1.98043 2.60536 2.23478 2.5 2.5 2.5H13.5C13.7652 2.5 14.0196 2.60536 14.2071 2.79289C14.3946 2.98043 14.5 3.23478 14.5 3.5ZM5.25 10C5.375 9.77563 5.49625 9.5425 5.61875 9.30375C6.265 9.28375 7.00688 8.83063 7.83563 7.94875C8.14813 8.55438 8.54688 8.90187 9.015 8.98312C9.515 9.06937 10.015 8.83437 10.5112 8.28312C10.8862 8.62875 11.5206 9 12.4987 9C12.6314 9 12.7585 8.94732 12.8523 8.85355C12.9461 8.75979 12.9987 8.63261 12.9987 8.5C12.9987 8.36739 12.9461 8.24021 12.8523 8.14645C12.7585 8.05268 12.6314 8 12.4987 8C11.3794 8 10.98 7.32 10.9462 7.25875C10.9095 7.17958 10.8522 7.11169 10.7803 7.06212C10.7084 7.01256 10.6246 6.98313 10.5375 6.97687C10.4488 6.97069 10.36 6.98829 10.2804 7.02784C10.2007 7.06739 10.1331 7.12746 10.0844 7.20188C9.66063 7.82688 9.3425 8.02437 9.185 7.9975C8.935 7.95437 8.61312 7.3725 8.48312 6.8725C8.45999 6.78249 8.41222 6.7007 8.34519 6.63633C8.27815 6.57195 8.19451 6.52754 8.10363 6.50806C8.01275 6.48859 7.91825 6.49483 7.83072 6.52609C7.7432 6.55734 7.66611 6.61237 7.60813 6.685C7.05313 7.36875 6.58938 7.79687 6.225 8.03875C7.2125 5.81062 7.05437 5.00187 6.825 4.5825C6.70937 4.365 6.41187 4 5.75625 4C4.97875 4 4.355 4.6875 4.08813 5.84125C3.94629 6.45256 3.92865 7.08612 4.03625 7.70437C4.1425 8.26062 4.35938 8.6875 4.67125 8.96187C4.48375 9.325 4.29062 9.67625 4.10875 10H3.5C3.36739 10 3.24021 10.0527 3.14645 10.1464C3.05268 10.2402 3 10.3674 3 10.5C3 10.6326 3.05268 10.7598 3.14645 10.8536C3.24021 10.9473 3.36739 11 3.5 11H3.5275C3.26125 11.445 3.08312 11.7244 3.07875 11.7306C3.00731 11.8423 2.98317 11.9779 3.01165 12.1074C3.04014 12.2369 3.1189 12.3498 3.23062 12.4213C3.34235 12.4927 3.47787 12.5168 3.60739 12.4883C3.73691 12.4599 3.84981 12.3811 3.92125 12.2694C3.94375 12.235 4.26312 11.7338 4.68937 11H12.5C12.6326 11 12.7598 10.9473 12.8536 10.8536C12.9473 10.7598 13 10.6326 13 10.5C13 10.3674 12.9473 10.2402 12.8536 10.1464C12.7598 10.0527 12.6326 10 12.5 10H5.25Z");

const EMPTY_PRIMARY: &str = "inline-flex items-center justify-center h-control px-4 rounded-full bg-brand text-white text-xs leading-[1.3] font-medium hover:bg-brand-600";
const EMPTY_GHOST: &str = "inline-flex items-center justify-center h-control px-4 rounded-full text-brand-text text-xs leading-[1.3] font-medium hover:bg-surface-2";

/// Figma Status badge tones (lib/contract-ui.ts).
fn status_style(st: &str) -> &'static str {
    match st {
        "DRAFT" => "bg-new-bg text-status-new", "SENT" => "bg-progress-bg text-brand-soft", "COMPLETED" => "bg-delivered-bg text-delivered",
        "DECLINED" => "bg-delayed-bg text-delayed", "VOIDED" => "bg-warning-bg text-warning", _ => "",
    }
}
fn signer_style(st: &str) -> &'static str {
    match st { "WAITING" | "VOIDED" => "bg-warning-bg text-warning", "SIGNED" => "bg-delivered-bg text-delivered", "DECLINED" => "bg-delayed-bg text-delayed", _ => "bg-new-bg text-muted" }
}

async fn call(t: ui::Toasts, path: String, body: Value) -> Option<Value> {
    match api::post::<Value, _>(&path, &body).await {
        Ok(v) => Some(v),
        Err(e) => { if !e.signed_out() { t.error(e.error); } None }
    }
}

#[path = "contract_editor.rs"]
pub mod editor;
#[path = "contract_templates.rs"]
pub mod templates;
#[path = "contract_bulk.rs"]
pub mod bulk;
#[path = "contract_branding.rs"]
pub mod branding;

// ───────────── Contracts list ─────────────

#[derive(Clone)]
enum Dlg { NewFolder(Option<String>), Rename(String, String), DeleteFolder(String, String), Move(String, String, Option<String>) }

const OPEN_KEY: &str = "omx-contract-folders-open";
/// localStorage through Reflect (it can throw in private mode: then nothing is remembered).
fn ls_call(method: &str, args: &[&str]) -> Option<JsValue> {
    let st = js_get(&window().into(), "localStorage");
    let f = js_get(&st, method).dyn_into::<js_sys::Function>().ok()?;
    let a = js_sys::Array::new();
    for x in args { a.push(&JsValue::from_str(x)); }
    f.apply(&st, &a).ok()
}
fn remembered_open() -> Vec<String> { ls_call("getItem", &[OPEN_KEY]).and_then(|v| v.as_string()).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default() }
fn remember_open(ids: Vec<String>) { let _ = ls_call("setItem", &[OPEN_KEY, &serde_json::to_string(&ids).unwrap_or_default()]); }

#[component]
pub fn ContractsList() -> impl IntoView {
    let q = use_query_map();
    let folder = Memo::new(move |_| q.with(|m| m.get("folder")));
    let data = RwSignal::new(None::<Value>);
    let err = RwSignal::new(None::<String>);
    let tick = RwSignal::new(0u32);
    let seq = StoredValue::new(0u32);
    Effect::new(move |_| {
        let f = folder.get();
        tick.track();
        let me = seq.get_value() + 1;
        seq.set_value(me);
        spawn_local(async move {
            let url = match f { Some(f) => format!("/api/contracts?folder={}", enc(&f)), None => "/api/contracts".into() };
            let r = api::get::<Value>(&url).await;
            if seq.try_get_value() != Some(me) { return; }
            match r {
                Ok(v) => { err.try_set(None); data.try_set(Some(v)); }
                Err(e) => if !e.signed_out() { err.try_set(Some(e.error)); },
            }
        });
    });
    let reload = Callback::new(move |_| tick.update(|t| *t += 1));
    let dlg = RwSignal::new(None::<Dlg>);
    let t = ui::toasts();
    let navigate = use_navigate();
    document().set_title("Contracts");
    // Folders the viewer opened (remembered), plus the path to the current folder.
    let open = RwSignal::new(HashSet::<String>::new());
    Effect::new(move |_| {
        let Some(d) = data.get() else { return };
        let mut set: HashSet<String> = remembered_open().into_iter().collect();
        let folders = arr(&d, "folders");
        let mut cur = folders.iter().find(|f| s(f, "id") == s(&d, "current")).cloned();
        while let Some(p) = cur.as_ref().and_then(|c| c["parentId"].as_str().map(|x| x.to_string())) {
            set.insert(p.clone());
            cur = folders.iter().find(|f| s(f, "id") == p).cloned();
        }
        open.set(set);
    });

    let close = Callback::new(move |_| dlg.set(None));
    let nav2 = navigate.clone();
    let dialogs = move || dlg.get().map(|d| match d {
        Dlg::NewFolder(parent) => {
            let nav = nav2.clone();
            let title = if parent.is_some() { "New subfolder" } else { "New folder" };
            view! { <Prompt title=title placeholder="e.g. Client A" confirm_label="Create folder" on_cancel=close
                on_confirm=Callback::new(move |name: String| {
                    let (parent, nav) = (parent.clone(), nav.clone());
                    spawn_local(async move {
                        if let Some(r) = call(t, "/api/contract-folders".into(), json!({ "name": name, "parentId": parent })).await {
                            dlg.set(None);
                            t.success("Folder created");
                            nav(&format!("/contracts?folder={}", s(&r, "id")), Default::default());
                            reload.run(());
                        }
                    });
                }) /> }.into_any()
        }
        Dlg::Rename(id, name) => {
            let old = name.clone();
            view! { <Prompt title="Rename folder" value=name confirm_label="Rename" on_cancel=close
                on_confirm=Callback::new(move |next: String| {
                    if next == old { dlg.set(None); return; }
                    let id = id.clone();
                    spawn_local(async move {
                        if call(t, format!("/api/contract-folders/{id}"), json!({ "name": next })).await.is_some() { dlg.set(None); t.success("Folder renamed"); reload.run(()); }
                    });
                }) /> }.into_any()
        }
        Dlg::DeleteFolder(id, name) => {
            let nav = nav2.clone();
            let nm = name.clone();
            view! { <Confirm title=format!("Delete “{name}”?") body="Its contracts and subfolders move up one level. No contract is deleted." confirm_label="Delete folder" danger=true on_cancel=close
                on_confirm=Callback::new(move |_| {
                    let (id, nav, nm) = (id.clone(), nav.clone(), nm.clone());
                    spawn_local(async move {
                        if let Some(r) = call(t, format!("/api/contract-folders/{id}/delete"), json!({})).await {
                            dlg.set(None);
                            t.success(format!("“{nm}” deleted"));
                            nav(&match r["parentId"].as_str() { Some(p) => format!("/contracts?folder={p}"), None => "/contracts".into() }, Default::default());
                            reload.run(());
                        }
                    });
                }) /> }.into_any()
        }
        Dlg::Move(id, title, from) => {
            let paths = data.get_untracked().map(|d| arr(&d, "paths")).unwrap_or_default();
            view! { <MoveDialog id=id title=title from=from paths=paths close=close done=Callback::new(move |_| { dlg.set(None); t.success("Contract moved"); reload.run(()); }) /> }.into_any()
        }
    });

    view! {
        {move || match (data.get(), err.get()) {
            (_, Some(e)) => view! { <div class="page"><p class="text-sm text-delayed" role="alert">{e}</p></div> }.into_any(),
            (None, None) => view! { <crate::ui::SkelPage kind="list" /> }.into_any(),
            (Some(d), None) => list_view(d, open, dlg),
        }}
        {dialogs}
    }
}

fn list_view(d: Value, open: RwSignal<HashSet<String>>, dlg: RwSignal<Option<Dlg>>) -> AnyView {
    let can_create = b(&d, "canCreate");
    let to_send = arr(&d, "toSend");
    let to_sign = arr(&d, "toSign");
    let current = s(&d, "current");
    let folder = d["folder"].clone();
    let folder_id = folder["id"].as_str().map(|x| x.to_string());
    let new_href = match &folder_id { Some(f) => format!("/contracts/new?folder={f}"), None => "/contracts/new".into() };
    let crumbs = arr(&d, "crumbs");
    let subfolders = arr(&d, "subfolders");
    let contracts = arr(&d, "contracts");
    let all = current == "all";
    let lock_note = if to_sign.is_empty() { "Only owners can create and send contracts. Ask an owner if something needs your signature." } else { "Only owners can create and send contracts. Sign the ones waiting for you below." };
    let ncrumbs = crumbs.len();
    let cols: Vec<(&str, &str)> = {
        let mut c = vec![("Contract", "pl-4"), ("Client", "w-[150px]"), ("Owner", "w-[130px]"), ("Signatures", "w-[96px]"), ("Status", "w-[116px]"), ("Last activity", "w-[116px]")];
        if can_create { c.push(("", "w-[56px] pr-2")); }
        c
    };
    view! {
        <div class="page space-y-8">
            <div class="flex flex-wrap lg:flex-nowrap items-end gap-3">
                <div class="mr-auto min-w-0 flex-1 max-w-[610px] lg:pr-1">
                    <h1 class="h1">"Contracts"</h1>
                    <p class="text-sm leading-[1.5] text-muted mt-1">{if can_create {
                        "Send contracts for legally binding e-signature. Every completed PDF is digitally sealed and independently verifiable."
                    } else { "Contracts you are a party to or that are shared with you. View and download only." }}</p>
                </div>
                {can_create.then(|| view! { <a href="/contracts/bulk" class="btn-secondary btn-sm">"Bulk send"</a> })}
                {can_create.then(|| view! { <a href="/contracts/templates" class="btn-secondary btn-sm">"Templates & clauses"</a> })}
                <a href="/verify" class="btn-secondary btn-sm">"Verify a document"</a>
                {can_create.then(|| view! { <a href=new_href.clone() class="btn-primary btn-sm">"New contract"</a> })}
            </div>

            {(!can_create).then(|| view! {
                <p class="rounded-lg bg-brand-subtle px-4 py-3 text-xs leading-[1.5] text-muted flex items-center gap-2">
                    <Svg html=lucide(lucide::LOCK, "size-4 text-brand-text shrink-0") /><span class="max-w-[470px]">{lock_note}</span>
                </p>
            })}

            {(!to_send.is_empty()).then(|| view! {
                <section class="rounded-2xl bg-surface-2 p-4 flex flex-col gap-3" aria-labelledby="to-send-title">
                    <h2 id="to-send-title" class="text-base leading-[1.4] font-semibold text-brand-text flex items-center gap-2"><Svg html=lucide(lc::BADGE_CHECK, "size-4 fill-brand-text text-surface-2") />"Waiting for you to send"</h2>
                    <ul class="flex flex-col gap-2">
                        {to_send.iter().map(|c| view! {
                            <li class="flex flex-wrap items-center gap-x-3 gap-y-2">
                                <span class="flex-1 min-w-0 text-sm leading-[1.5]"><span class="font-semibold">{s(c, "title")}</span>" "<span class="text-muted ml-1">{s(c, "note")}</span></span>
                                <A href=format!("/contracts/{}", s(c, "id")) attr:class="btn-primary btn-sm">"Review & send"</A>
                            </li>
                        }).collect_view()}
                    </ul>
                </section>
            })}

            {(!to_sign.is_empty()).then(|| view! {
                <div class="rounded-xl border border-selected bg-brand-subtle p-4 space-y-3">
                    <h2 class="text-base leading-[1.4] font-semibold flex items-center gap-2"><Svg html=lucide(lc::FILE_CHECK, "size-4 text-brand-text") />"Waiting for your signature"</h2>
                    <ul class="space-y-2">
                        {to_sign.iter().map(|x| view! {
                            <li class="flex items-center gap-3">
                                <span class="flex-1 text-sm"><span class="font-semibold">{s(x, "title")}</span>" "<span class="text-muted ml-1">{format!("from {}", s(x, "from"))}</span></span>
                                <a href=format!("/sign/{}", s(x, "token")) class="btn-primary btn-sm">"Review & sign"</a>
                            </li>
                        }).collect_view()}
                    </ul>
                </div>
            })}

            <div class="grid gap-4 lg:grid-cols-[260px_minmax(0,1fr)] row-stretch">
                {folder_tree(&d, open, dlg)}
                <div class="flex flex-col gap-4 min-w-0">
                    <div class="flex flex-wrap items-center gap-2 min-h-[35px]">
                        <nav aria-label="Folder path" class="flex-1 min-w-0 flex flex-wrap items-center gap-1 text-sm">
                            <A href="/contracts" attr:class=if all { "hover:text-fg font-semibold text-fg" } else { "hover:text-fg text-muted" }>"All contracts"</A>
                            {(current == "none").then(|| view! { <Svg html=lucide(lucide::CHEVRON_RIGHT, "size-4 text-faint") /><span class="font-semibold">"Not in a folder"</span> })}
                            {crumbs.into_iter().enumerate().map(|(i, c)| view! {
                                <span class="flex items-center gap-1">
                                    <Svg html=lucide(lucide::CHEVRON_RIGHT, "size-4 text-faint") />
                                    {if i == ncrumbs - 1 {
                                        view! { <span class="font-semibold" aria-current="page">{s(&c, "name")}</span> }.into_any()
                                    } else {
                                        let name = s(&c, "name");
                                        view! { <A href=format!("/contracts?folder={}", s(&c, "id")) attr:class="text-muted hover:text-fg">{name}</A> }.into_any()
                                    }}
                                </span>
                            }).collect_view()}
                        </nav>
                        {(can_create && folder_id.is_some() && (n(&folder, "depth") as usize + 1) < 5).then(|| {
                            let id = folder_id.clone();
                            view! { <button type="button" class="btn-secondary btn-sm" on:click=move |_| dlg.set(Some(Dlg::NewFolder(id.clone())))>
                                <Svg html=lucide(lc::FOLDER_PLUS, "size-3.5") />"New subfolder"</button> }
                        })}
                        {(can_create && folder_id.is_some()).then(|| {
                            let (id, name) = (s(&folder, "id"), s(&folder, "name"));
                            let (id2, name2) = (id.clone(), name.clone());
                            view! {
                                <button type="button" aria-label=format!("Rename {name}") title="Rename" class="size-control grid place-items-center rounded-full border border-line text-muted hover:text-fg hover:bg-surface-2"
                                    on:click=move |_| dlg.set(Some(Dlg::Rename(id.clone(), name.clone())))><Svg html=lucide(lucide::PENCIL, "size-4") /></button>
                                <button type="button" aria-label=format!("Delete {name2}") title="Delete folder" class="size-control grid place-items-center rounded-full border border-line text-muted hover:text-delayed hover:bg-surface-2"
                                    on:click=move |_| dlg.set(Some(Dlg::DeleteFolder(id2.clone(), name2.clone())))><Svg html=lucide(lucide::TRASH, "size-4") /></button>
                            }
                        })}
                    </div>
                    {(!subfolders.is_empty()).then(move || view! {
                        <ul class="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">
                            {subfolders.into_iter().map(|f| {
                                let (name, count) = (s(&f, "name"), n(&f, "count"));
                                view! {
                                    <li><A href=format!("/contracts?folder={}", s(&f, "id")) attr:class="card px-4 h-[56px] flex items-center gap-3 hover:bg-surface-2">
                                        <Svg html=lucide(lc::FOLDER, "size-5 text-brand-text shrink-0") /><span class="flex-1 truncate text-sm font-semibold">{name}</span>
                                        <span class="text-xs text-muted tabular-nums">{count}</span>
                                    </A></li>
                                }
                            }).collect_view()}
                        </ul>
                    })}
                    // Phones: one card per contract (title, client, status, signatures, last activity).
                    {(!contracts.is_empty()).then({ let list = contracts.clone(); move || view! {
                        <ul class="md:hidden flex flex-col gap-2" aria-label="Contracts">
                            {list.into_iter().map(|c| {
                                let client = c["client"].as_str().unwrap_or("").to_string();
                                let sig = (n(&c, "signers") > 0).then(|| format!("{}/{} signed", n(&c, "signed"), n(&c, "signers")));
                                let meta: Vec<String> = [Some(client).filter(|x| !x.is_empty()), sig, Some(s(&c, "lastActivity")).filter(|x| !x.is_empty())].into_iter().flatten().collect();
                                let meta = meta.join(" · ");
                                let (href_to, title, label) = (format!("/contracts/{}", s(&c, "id")), s(&c, "title"), s(&c, "statusLabel"));
                                let tag_cls = format!("tag leading-[1.3] font-medium shrink-0 {}", status_style(&s(&c, "status")));
                                view! {
                                    <li><A href=href_to attr:class="card block p-4 active:bg-surface-2">
                                        <span class="flex items-start gap-3">
                                            <span class="min-w-0 flex-1 text-[15px] leading-[1.4] font-semibold line-clamp-2 break-words">{title}</span>
                                            <span class=tag_cls>{label}</span>
                                        </span>
                                        <span class="block text-[13px] leading-[1.5] text-muted mt-1 truncate">{meta}</span>
                                    </A></li>
                                }
                            }).collect_view()}
                        </ul>
                    }})}
                    <div class=if contracts.is_empty() { "card overflow-x-auto" } else { "card overflow-x-auto max-md:hidden" }>
                        <table class="w-full min-w-[940px] text-sm table-fixed">
                            <thead class="bg-surface-2/60">
                                <tr>{cols.into_iter().map(|(l, c)| view! { <th class=format!("text-left text-xs leading-[1.3] font-semibold text-faint h-9 {c}")>{l}</th> }).collect_view()}</tr>
                            </thead>
                            <tbody>
                                {contracts.iter().map(|c| {
                                    let (id, title) = (s(c, "id"), s(c, "title"));
                                    let from = c["folderId"].as_str().map(|x| x.to_string());
                                    let (mid, mtitle, ttitle) = (id.clone(), title.clone(), title.clone());
                                    view! {
                                        <tr class="border-t border-line hover:bg-surface-2/60">
                                            <td class="pl-4 pr-4 py-2 h-[52px]">
                                                <A href=format!("/contracts/{id}") attr:title=ttitle attr:class="font-semibold hover:text-brand-text line-clamp-2 break-words">{title}</A>
                                                {(all && from.is_some()).then(|| view! {
                                                    <span class="block text-xs text-muted truncate"><span class="inline-block mr-1 -mt-0.5 align-middle"><Svg html=lucide(lc::FOLDER, "size-3") /></span>{s(c, "folderPath")}</span>
                                                })}
                                            </td>
                                            <td class="text-muted truncate pr-3">{c["client"].as_str().unwrap_or("—").to_string()}</td>
                                            <td class="text-muted">{s(c, "owner")}</td>
                                            <td class="tabular-nums text-muted">{if n(c, "signers") > 0 {
                                                view! { <span>{format!("{}/{}", n(c, "signed"), n(c, "signers"))}</span> }.into_any()
                                            } else { view! { <span aria-label="No signers">"—"</span> }.into_any() }}</td>
                                            <td><span class=format!("tag leading-[1.3] font-medium {}", status_style(&s(c, "status")))>{s(c, "statusLabel")}</span></td>
                                            <td class="text-muted">{s(c, "lastActivity")}</td>
                                            {can_create.then(|| view! {
                                                <td class="pr-2"><button type="button" aria-label=format!("Move {mtitle} to a folder") title="Move to folder"
                                                    class="size-control grid place-items-center rounded-full text-muted hover:text-fg hover:bg-hover"
                                                    on:click=move |_| dlg.set(Some(Dlg::Move(mid.clone(), mtitle.clone(), from.clone())))><Svg html=lucide(lc::FOLDER_INPUT, "size-4") /></button></td>
                                            })}
                                        </tr>
                                    }
                                }).collect_view()}
                                {contracts.is_empty().then(|| view! {
                                    <tr><td colspan=if can_create { "7" } else { "6" } class="border-t border-line pb-6">
                                        <div class="flex flex-col items-center gap-2.5 pt-6 pb-2 text-center">
                                            <span class="size-14 rounded-full bg-brand-subtle grid place-items-center"><Svg html=fill(SIGNATURE_FILL, "size-6 text-brand-text") /></span>
                                            <h3 class="text-base leading-[1.4] font-semibold text-fg">{if !all { "No contracts in this folder" } else if can_create { "Send your first contract" } else { "No contracts shared with you yet" }}</h3>
                                            <p class="text-xs leading-[1.5] text-muted max-w-[420px]">{if can_create { "Use a template, fill in the details and send it for signing." } else { "Contracts you sign or that are shared with you appear here." }}</p>
                                            {can_create.then(|| view! { <div class="flex flex-wrap justify-center gap-2">
                                                <a href="/contracts/new" class=EMPTY_PRIMARY>"New contract"</a>
                                                <a href="/contracts/templates" class=EMPTY_GHOST>"Browse templates"</a>
                                            </div> })}
                                        </div>
                                    </td></tr>
                                })}
                            </tbody>
                        </table>
                    </div>
                </div>
            </div>
        </div>
    }.into_any()
}

/// FolderTree (Folders.tsx): All contracts, Not in a folder, then the folders with collapsible subfolders.
fn folder_tree(d: &Value, open: RwSignal<HashSet<String>>, dlg: RwSignal<Option<Dlg>>) -> impl IntoView {
    let current = s(d, "current");
    let items = arr(d, "folders");
    let can_edit = b(d, "canCreate");
    let row = |href: String, active: bool, icon: String, label: String, count: u64, depth: u64, extra: Option<AnyView>| view! {
        <div class=if active { "flex items-center rounded-full bg-brand-subtle text-brand-text" } else { "flex items-center rounded-full text-muted hover:bg-surface-2 hover:text-fg" }
            style=format!("padding-left:{}px", depth * 16)>
            {extra.unwrap_or_else(|| view! { <span class="w-[35px] shrink-0" aria-hidden="true"></span> }.into_any())}
            <A href=href attr:aria-current=active.then_some("page") attr:class="flex-1 min-w-0 h-control flex items-center gap-2 pr-3 text-sm">
                <Svg html=icon /><span class="truncate flex-1">{label}</span><span class="text-xs tabular-nums opacity-80">{count}</span>
            </A>
        </div>
    };
    let empty_note = if can_edit { "No folders yet. Create one to group contracts by client, team or year." } else { "No folders yet." };
    let items2 = items.clone();
    let cur2 = current.clone();
    view! {
        <nav aria-label="Contract folders" class="flex flex-col gap-1">
            {row("/contracts".into(), current == "all", lucide(lc::LAYERS, "size-4 shrink-0"), "All contracts".into(), n(d, "allCount"), 0, None)}
            {row("/contracts?folder=none".into(), current == "none", lucide(lc::INBOX, "size-4 shrink-0"), "Not in a folder".into(), n(d, "unfiledCount"), 0, None)}
            <div class="flex items-center justify-between mt-3 mb-1 pl-3">
                <span class="eyebrow">"Folders"</span>
                {can_edit.then(|| view! {
                    <button type="button" aria-label="New folder" title="New folder" class="size-control grid place-items-center rounded-full text-muted hover:text-fg hover:bg-surface-2"
                        on:click=move |_| dlg.set(Some(Dlg::NewFolder(None)))><Svg html=lucide(lc::FOLDER_PLUS, "size-4") /></button>
                })}
            </div>
            {items.is_empty().then(|| view! { <p class="pl-3 text-xs text-faint">{empty_note}</p> })}
            {move || {
                let o = open.get();
                let parent_of = |id: &str| items2.iter().find(|x| s(x, "id") == id).and_then(|x| x["parentId"].as_str().map(|p| p.to_string()));
                items2.iter().filter(|f| {
                    let mut p = f["parentId"].as_str().map(|x| x.to_string());
                    while let Some(pid) = p { if !o.contains(&pid) { return false; } p = parent_of(&pid); }
                    true
                }).map(|f| {
                    let (id, name) = (s(f, "id"), s(f, "name"));
                    let active = cur2 == id;
                    let is_open = o.contains(&id);
                    let extra = b(f, "hasChildren").then(|| {
                        let id2 = id.clone();
                        view! {
                            <button type="button" aria-expanded=is_open.to_string() aria-label=format!("{} {name}", if is_open { "Collapse" } else { "Expand" })
                                class="size-control shrink-0 grid place-items-center rounded-full hover:bg-hover"
                                on:click=move |_| {
                                    open.update(|o| { if !o.remove(&id2) { o.insert(id2.clone()); } });
                                    remember_open(open.get_untracked().into_iter().collect());
                                }>
                                <Svg html=lucide(lucide::CHEVRON_RIGHT, if is_open { "size-4 transition-transform rotate-90" } else { "size-4 transition-transform" }) />
                            </button>
                        }.into_any()
                    });
                    row(format!("/contracts?folder={id}"), active, lucide(if active { lc::FOLDER_OPEN } else { lc::FOLDER }, "size-4 shrink-0"), name.clone(), n(f, "count"), n(f, "depth"), extra)
                }).collect_view()
            }}
        </nav>
    }
}

/// MoveContractButton's dialog.
#[component]
fn MoveDialog(id: String, title: String, from: Option<String>, paths: Vec<Value>, close: Callback<()>, done: Callback<()>) -> impl IntoView {
    let to = RwSignal::new(from.clone().unwrap_or_default());
    let busy = RwSignal::new(false);
    let t = ui::toasts();
    let from = from.unwrap_or_default();
    let sel = format!("mv-{id}");
    let submit = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        busy.set(true);
        let id = id.clone();
        spawn_local(async move {
            let ok = call(t, format!("/api/contracts/{id}/move"), json!({ "folderId": to.get_untracked() })).await.is_some();
            busy.try_set(false);
            if ok { done.run(()); }
        });
    };
    view! {
        <Modal title="Move to folder".to_string() description=title size="480" close=close>
            <form class="flex flex-col gap-4" on:submit=submit>
                <div><label class="label" for=sel.clone()>"Folder"</label>
                    <select id=sel class="input" prop:value=to on:change=move |e| to.set(event_target_value(&e))>
                        <option value="">"Not in a folder"</option>
                        {paths.iter().map(|f| view! { <option value=s(f, "id")>{s(f, "path")}</option> }).collect_view()}
                    </select></div>
                <p class="text-xs leading-[1.5] text-muted">"Moving only changes where the contract is filed. Its text, signatures and seal don’t change."</p>
                <div class="flex justify-end gap-3">
                    <button type="button" class="btn-secondary btn-sm" on:click=move |_| close.run(())>"Cancel"</button>
                    <button type="submit" class="btn-primary btn-sm" disabled=move || busy.get() || to.get() == from>{move || if busy.get() { "Moving…" } else { "Move" }}</button>
                </div>
            </form>
        </Modal>
    }
}

// ───────────── Contract page ─────────────

#[derive(Clone, PartialEq)]
enum Ask { DeleteDraft, Delete, Send, Void }

#[component]
pub fn ContractPage() -> impl IntoView {
    let params = use_params_map();
    let id = Memo::new(move |_| params.with(|p| p.get("id")).unwrap_or_default());
    let data = RwSignal::new(None::<Value>);
    let err = RwSignal::new(None::<(u16, String)>);
    let tick = RwSignal::new(0u32);
    let seq = StoredValue::new(0u32);
    Effect::new(move |_| {
        let id = id.get();
        tick.track();
        let me = seq.get_value() + 1;
        seq.set_value(me);
        spawn_local(async move {
            let r = api::get::<Value>(&format!("/api/contracts/{}", enc(&id))).await;
            if seq.try_get_value() != Some(me) { return; }
            match r {
                Ok(v) => { document().set_title(&s(&v, "title")); err.try_set(None); data.try_set(Some(v)); }
                Err(e) => if !e.signed_out() { document().set_title("Contract"); err.try_set(Some((e.status, e.error))); },
            }
        });
    });
    let reload = Callback::new(move |_| tick.update(|t| *t += 1));
    let ask = RwSignal::new(None::<Ask>);
    let busy = RwSignal::new(None::<&'static str>);
    let t = ui::toasts();
    let navigate = use_navigate();

    let run = move |path: &'static str, body: Value, ok: &'static str, label: &'static str| {
        let id = id.get_untracked();
        busy.set(Some(label));
        spawn_local(async move {
            let r = call(t, format!("/api/contracts/{id}/{path}"), body).await;
            busy.try_set(None);
            if r.is_some() { if !ok.is_empty() { t.success(ok); } reload.run(()); }
        });
    };
    let nav = navigate.clone();
    let copy_as_draft = Callback::new(move |ok: &'static str| {
        let id = id.get_untracked();
        let nav = nav.clone();
        busy.set(Some("copy"));
        spawn_local(async move {
            let r = call(t, format!("/api/contracts/{id}/duplicate"), json!({})).await;
            busy.try_set(None);
            if let Some(r) = r { t.success(ok); nav(&format!("/contracts/{}/edit", s(&r, "id")), Default::default()); }
        });
    });
    let nav3 = navigate.clone();
    let delete = move || {
        let id = id.get_untracked();
        let nav = nav3.clone();
        busy.set(Some("delete"));
        spawn_local(async move {
            let r = call(t, format!("/api/contracts/{id}/delete"), json!({})).await;
            busy.try_set(None);
            if r.is_some() { nav("/contracts", Default::default()); }
        });
    };
    let close = Callback::new(move |_| ask.set(None));
    let dialogs = move || {
        let d = data.get()?;
        let delete = delete.clone();
        Some(match ask.get()? {
            Ask::DeleteDraft => view! { <Confirm title="Delete this draft?" body="This can't be undone." confirm_label="Delete" danger=true on_cancel=close
                on_confirm=Callback::new(move |_| { ask.set(None); delete(); }) /> }.into_any(),
            Ask::Delete => view! { <Confirm title="Delete this contract?" body=format!("{}. The contract, its signatures, audit trail and sealed PDF are deleted, so the signed copy can no longer be checked on Verify. Projects linked to it stay, without a contract. This can’t be undone.", s(&d, "title"))
                confirm_label="Delete contract" danger=true on_cancel=close on_confirm=Callback::new(move |_| { ask.set(None); delete(); }) /> }.into_any(),
            Ask::Send => view! { <Confirm title="Send for signature?" body="Signers get an email with their personal link. The contract text is locked once sent." confirm_label="Send" on_cancel=close
                on_confirm=Callback::new(move |_| { ask.set(None); run("send", json!({}), "Sent for signature", "send"); }) /> }.into_any(),
            Ask::Void => view! { <Prompt title="Void this contract?" body="Signers can no longer sign and their links stop working. The reason is recorded in the audit trail." placeholder="Reason" confirm_label="Void contract" danger=true on_cancel=close
                on_confirm=Callback::new(move |reason: String| { ask.set(None); run("void", json!({ "reason": reason }), "Contract voided", "void"); }) /> }.into_any(),
        })
    };

    view! {
        {move || match (data.get(), err.get()) {
            (_, Some((404, _))) => not_found().into_any(),
            (_, Some((_, e))) => view! { <div class="page"><p class="text-sm text-delayed" role="alert">{e}</p></div> }.into_any(),
            (None, None) => view! { <crate::ui::SkelPage kind="detail" /> }.into_any(),
            (Some(d), None) => detail_view(d, ask, busy, run, copy_as_draft),
        }}
        {dialogs}
    }
}

/// Figma 404 — Not found (2033:2734), inside the app shell.
fn not_found() -> impl IntoView {
    view! {
        <div class="page grid place-items-center min-h-[60vh]">
            <div class="text-center flex flex-col items-center gap-4 max-w-[560px]">
                <p class="text-[64px] leading-[1.1] font-bold tracking-[-1.28px] text-brand-text">"404"</p>
                <h1 class="text-2xl leading-[1.25] font-bold tracking-[-0.12px]">"This page doesn’t exist"</h1>
                <p class="text-base leading-[1.5] text-muted text-center">"The link may be broken, or the item was deleted."</p>
                <A href="/dashboard" attr:class="btn-primary">"Back to Overview"</A>
            </div>
        </div>
    }
}

/// StatusBanner: neutral raised surface, amber clock, title, muted body, actions on the right.
fn banner(title: String, body: String, actions: Option<AnyView>) -> impl IntoView {
    view! {
        <div class="callout flex-col sm:flex-row" role="status">
            <div class="flex-1 min-w-0 flex gap-3">
                <Svg html=lucide(lucide::CLOCK, "size-[18px] shrink-0 mt-0.5 text-warning") />
                <div class="min-w-0">
                    <p class="font-semibold text-fg">{title}</p>
                    {(!body.is_empty()).then(|| view! { <p class="text-xs leading-[1.5] mt-0.5 max-w-[560px]">{body}</p> })}
                </div>
            </div>
            {actions.map(|a| view! { <div class="flex flex-wrap items-center gap-2 shrink-0 self-start sm:self-center">{a}</div> })}
        </div>
    }
}

fn spans(v: &Value) -> impl IntoView {
    v.as_array().cloned().unwrap_or_default().into_iter().map(|x| {
        let text = s(&x, "text");
        let mut node = view! { <span>{text}</span> }.into_any();
        if b(&x, "u") { node = view! { <u class="underline-offset-2">{node}</u> }.into_any(); }
        if b(&x, "i") { node = view! { <em>{node}</em> }.into_any(); }
        if b(&x, "b") { node = view! { <strong class="font-semibold text-fg">{node}</strong> }.into_any(); }
        node
    }).collect_view()
}

/// DocumentBody.tsx: the contract's rich text as elements (never HTML).
pub(crate) fn document_body(blocks: Vec<Value>) -> impl IntoView {
    let intro = blocks.iter().position(|b| s(b, "type") != "h1");
    view! {
        <div class="flex flex-col gap-3 text-muted">
            {blocks.iter().enumerate().map(|(i, bl)| match s(bl, "type").as_str() {
                "h1" => view! { <h2 class="text-2xl leading-[1.25] font-bold tracking-[-0.12px] text-fg">{spans(&bl["spans"])}</h2> }.into_any(),
                "h2" => view! { <h3 class="text-base leading-[1.4] font-semibold text-fg mt-2">{spans(&bl["spans"])}</h3> }.into_any(),
                "p" => view! { <p class=if Some(i) == intro { "text-base leading-[1.5]" } else { "text-sm leading-[1.5]" }>{spans(&bl["spans"])}</p> }.into_any(),
                t => {
                    let items = arr(bl, "items").into_iter().map(|it| view! { <li class="pl-1 marker:text-subtle">{spans(&it)}</li> }).collect_view();
                    if t == "ol" { view! { <ol class="text-sm leading-[1.5] pl-5 flex flex-col gap-1.5 list-decimal">{items}</ol> }.into_any() }
                    else { view! { <ul class="text-sm leading-[1.5] pl-5 flex flex-col gap-1.5 list-disc">{items}</ul> }.into_any() }
                }
            }).collect_view()}
        </div>
    }
}

fn detail_view(d: Value, ask: RwSignal<Option<Ask>>, busy: RwSignal<Option<&'static str>>, run: impl Fn(&'static str, Value, &'static str, &'static str) + Copy + 'static, copy_as_draft: Callback<&'static str>) -> AnyView {
    let id = s(&d, "id");
    let status = s(&d, "status");
    let can_manage = b(&d, "canManage");
    let is_owner = b(&d, "isOwner");
    let can_send = b(&d, "canSend");
    let needs_seal = b(&d, "needsSeal");
    let t = ui::toasts();
    let pending = move || busy.get().is_some();
    let void_button = move || view! { <button class="btn-ghost text-brand-text hover:text-brand-text" disabled=pending on:click=move |_| ask.set(Some(Ask::Void))>"Void contract"</button> };
    let kind = d["kindLabel"].as_str().map(|x| x.to_string());
    let seal = d["seal"].clone();
    let copy_link = move |token: String, label: String| view! {
        <button type="button" class="btn-tonal btn-sm" on:click=move |_| {
            let url = format!("{}/sign/{token}", window().location().origin().unwrap_or_default());
            if copy_text(&url) { t.success("Signing link copied"); } else { let _ = window().prompt_with_message_and_default("Copy the signing link", &url); }
        }><Svg html=lucide(lc::LINK_2, "size-3.5") />{label}</button>
    };
    let sequential = b(&d, "sequential");

    view! {
        <div class="page space-y-8">
            <div class="flex flex-wrap items-center gap-x-6 gap-y-3">
                <div class="mr-auto min-w-0">
                    <div class="flex items-center gap-3 flex-wrap">
                        <h1 class="h1">{s(&d, "title")}</h1>
                        <span class=format!("tag {}", status_style(&status))>{s(&d, "statusLabel")}</span>
                        {kind.clone().map(|k| view! { <span class="tag-neutral">{k}</span> })}
                    </div>
                    <p class="text-sm leading-[1.5] text-muted mt-1">{s(&d, "subtitle")}</p>
                </div>
                // ContractActions: Delete first, then the signing link / signed PDF, then the status's own actions.
                <div class="flex flex-wrap items-center gap-2">
                    {if status == "DRAFT" && is_owner {
                        Some(view! { <button class="btn-ghost text-delayed hover:text-delayed" disabled=pending on:click=move |_| ask.set(Some(Ask::DeleteDraft))>"Delete"</button> }.into_any())
                    } else if b(&d, "canDelete") {
                        Some(view! { <button class="btn-ghost text-delayed hover:text-delayed" disabled=pending on:click=move |_| ask.set(Some(Ask::Delete))>"Delete"</button> }.into_any())
                    } else { None }}
                    {d["mySign"].is_object().then(|| view! { <a class="btn-ghost text-brand-text hover:text-brand-text" href=format!("/sign/{}", s(&d["mySign"], "token"))>{s(&d["mySign"], "label")}</a> })}
                    {b(&d, "hasPdf").then(|| view! { <a class="btn-primary" href=format!("/api/contracts/{id}/pdf") download="" rel="external">"Signed PDF"</a> })}
                    {(needs_seal && can_manage).then(|| view! {
                        <button class="btn-primary" disabled=pending on:click=move |_| run("finalize", json!({}), "PDF sealed", "finalize")>
                            {move || if busy.get() == Some("finalize") { "Sealing…" } else { "Finalize & seal PDF" }}
                        </button>
                    })}
                    {(status == "DRAFT" && (is_owner || can_send)).then(|| view! {
                        {is_owner.then(|| view! { <a href=format!("/contracts/{id}/edit") class="btn-outline"><Svg html=lucide(lucide::PENCIL, "size-4") />"Edit"</a> })}
                        <a href=format!("/api/contracts/{id}/preview") target="_blank" rel="noopener noreferrer" class="btn-outline"><Svg html=lucide(lc::EYE, "size-4") />"Preview PDF"</a>
                        {can_send.then(|| view! {
                            <button class="btn-primary" disabled=pending on:click=move |_| ask.set(Some(Ask::Send))>
                                <Svg html=lucide(lc::SEND, "size-4") />{move || if busy.get() == Some("send") { "Sending…" } else { "Send for signature" }}
                            </button>
                        })}
                    })}
                    {(status == "SENT" && !needs_seal && can_manage).then(|| view! {
                        {void_button()}
                        <button class="btn-primary" disabled=pending on:click=move |_| run("remind", json!({}), "Reminder sent", "remind")>
                            <Svg html=lucide(lc::BELL, "size-4") />{move || if busy.get() == Some("remind") { "Sending…" } else { "Send reminder" }}
                        </button>
                    })}
                    {(status == "DECLINED" && can_manage).then(|| view! {
                        {void_button()}
                        <button class="btn-primary" disabled=pending on:click=move |_| copy_as_draft.run("New draft created: edit it and send it again")>
                            {move || if busy.get() == Some("copy") { "Copying…" } else { "Edit and resend" }}</button>
                    })}
                    {(status == "VOIDED" && can_manage).then(|| view! {
                        <button class="btn-primary" disabled=pending on:click=move |_| copy_as_draft.run("Copied as a new draft")>
                            {move || if busy.get() == Some("copy") { "Copying…" } else { "Duplicate as new draft" }}</button>
                    })}
                </div>
            </div>

            {(d["waiting"].is_object() || d["declined"].is_object() || d["voided"].is_object() || d["scope"].is_object()).then(|| view! {
                <div class="space-y-4">
                    {d["waiting"].is_object().then(|| {
                        let w = d["waiting"].clone();
                        let links = arr(&w, "links");
                        banner(s(&w, "title"), s(&w, "body"), (!links.is_empty()).then(|| links.into_iter().map(|l| copy_link(s(&l, "token"), s(&l, "label"))).collect_view().into_any()))
                    })}
                    {d["declined"].is_object().then(|| {
                        let x = d["declined"].clone();
                        let msg = x["message"].is_object().then(|| view! { <a class="btn-tonal btn-sm" href=s(&x["message"], "href")>{s(&x["message"], "label")}</a> }.into_any());
                        banner(s(&x, "title"), s(&x, "body"), msg)
                    })}
                    {d["voided"].is_object().then(|| banner(s(&d["voided"], "title"), s(&d["voided"], "body"), None))}
                    {d["scope"].is_object().then(|| scope_banner(d["scope"].clone(), s(&d, "title"), s(&d, "id")))}
                </div>
            })}

            {match s(&seal, "kind").as_str() {
                "pdf" => {
                    let ok = b(&seal, "ok");
                    Some(view! {
                        <div class=if ok { "rounded-xl p-4 flex gap-3 items-start bg-delivered-bg" } else { "rounded-xl p-4 flex gap-3 items-start bg-delayed-bg" }>
                            {if ok { view! { <Svg html=lucide(lucide::SHIELD_CHECK, "size-5 text-delivered fill-delivered/30 shrink-0") /> }.into_any() }
                             else { view! { <Svg html=lucide(lucide::TRIANGLE_ALERT, "size-4 text-delayed shrink-0 mt-0.5") /> }.into_any() }}
                            <div class="min-w-0">
                                <p class=if ok { "text-sm leading-[1.5] font-semibold text-delivered" } else { "text-sm leading-[1.5] font-semibold text-delayed" }>{s(&seal, "title")}</p>
                                <p class="text-xs leading-[1.5] text-muted mt-1">{s(&seal, "body")}</p>
                                <p class="text-xs leading-[1.5] text-faint break-all mt-1">{format!("PDF SHA-256: {}", s(&seal, "hash"))}</p>
                            </div>
                        </div>
                    }.into_any())
                }
                "none" => Some(view! {
                    <div class="rounded-xl bg-surface-2 p-4 flex gap-3 items-start">
                        <Svg html=lucide(lucide::LOCK, "size-4 text-delivered shrink-0 mt-0.5") />
                        <div class="min-w-0">
                            <p class="text-sm leading-[1.5] font-semibold">{s(&seal, "title")}</p>
                            <p class="text-xs leading-[1.5] text-muted mt-1">{s(&seal, "body")}</p>
                        </div>
                    </div>
                }.into_any()),
                _ => None,
            }}

            <div class="grid grid-cols-1 lg:grid-cols-[minmax(0,1fr)_420px] gap-4 items-start">
                <div class="card p-6 md:p-8 min-w-0">
                    {d["documentHash"].as_str().map(|h| view! {
                        <p class="text-xs leading-[1.5] text-faint mb-3 flex items-center gap-1.5"><Svg html=lucide(lucide::LOCK, "size-3 shrink-0") />{format!("Document SHA-256 (frozen when sent): {h}")}</p>
                    })}
                    {document_body(arr(&d, "blocks"))}
                </div>

                <div class="space-y-4 min-w-0">
                    {kind.map(|k| view! {
                        <div class="card p-6">
                            <div class="flex items-center gap-2 mb-3">
                                <h2 class="text-base leading-[1.4] font-semibold flex-1">"Contract type"</h2>
                                <span class="tag-neutral">{k}</span>
                            </div>
                            <dl class="flex flex-col gap-2">
                                {arr(&d, "keyTerms").into_iter().map(|kv| view! {
                                    <div class="flex items-baseline gap-3 text-sm leading-[1.5]">
                                        <dt class="w-32 shrink-0 text-xs text-muted">{kv[0].as_str().unwrap_or_default().to_string()}</dt>
                                        <dd class="flex-1 min-w-0 text-fg tabular-nums">{kv[1].as_str().unwrap_or_default().to_string()}</dd>
                                    </div>
                                }).collect_view()}
                            </dl>
                        </div>
                    })}
                    <div class="card p-6">
                        <h2 class="text-base leading-[1.4] font-semibold mb-3">"Signers"{sequential.then(|| view! { " "<span class="text-sm leading-[1.5] font-normal text-muted ml-0.5">"(in order)"</span> })}</h2>
                        <ul class="space-y-2">
                            {arr(&d, "signers").into_iter().map(|x| view! {
                                <li class="rounded-lg bg-surface-2 p-3 space-y-0.5">
                                    <div class="flex items-center gap-2">
                                        <span class="text-sm leading-[1.5] font-semibold flex-1">{format!("{}. {}", n(&x, "order") + 1, s(&x, "name"))}</span>
                                        <span class=format!("tag {}", signer_style(&s(&x, "state")))>{s(&x, "label")}</span>
                                    </div>
                                    <p class="text-xs leading-[1.5] text-muted">{s(&x, "email")}</p>
                                    <p class="text-xs leading-[1.5] text-faint">{s(&x, "detail")}</p>
                                </li>
                            }).collect_view()}
                        </ul>
                    </div>
                    <div class="card p-6">
                        <div class="flex items-center gap-2 mb-3">
                            <h2 class="text-base leading-[1.4] font-semibold flex-1">"Audit trail"</h2>
                            {if b(&d, "chainValid") {
                                view! { <span class="text-xs text-delivered flex items-center gap-1"><Svg html=lucide(lucide::SHIELD_CHECK, "size-3.5 fill-delivered/30") />"chain intact"</span> }.into_any()
                            } else { view! { <span class="tag-delayed">{format!("tampered at #{}", n(&d, "brokenAt"))}</span> }.into_any() }}
                        </div>
                        <ol class="space-y-3">
                            {arr(&d, "audit").into_iter().map(|e| view! {
                                <li class="pl-3 border-l-2 border-line-strong">
                                    <p class="text-sm leading-[1.5]"><span class="font-semibold">{s(&e, "action")}</span>" "<span class="text-xs text-muted">{format!("· {}", s(&e, "time"))}</span></p>
                                    <p class="text-xs leading-[1.5] text-muted [overflow-wrap:anywhere] mt-0.5" title=s(&e, "actor")>{format!("{}{}", s(&e, "who"), e["detail"].as_str().map(|x| format!(" — {x}")).unwrap_or_default())}</p>
                                    <p class="text-xs leading-[1.5] text-faint mt-0.5" title=s(&e, "hash")>{format!("#{} {}", n(&e, "seq"), s(&e, "short"))}</p>
                                </li>
                            }).collect_view()}
                        </ol>
                    </div>
                </div>
            </div>
        </div>
    }.into_any()
}

/// ScopeBanner (ContractBanners.tsx): hours logged on out-of-scope tasks of the linked boards, and "Raise change request".
/// The "Raise change request" dialog: makes a draft priced from this contract, with the out-of-scope tasks as its schedule.
fn change_request_modal(sc: Value, contract_title: String, id: String, boards: Vec<String>, wher: String, close: Callback<()>) -> impl IntoView {
    let t = ui::toasts();
    let navigate = use_navigate();
    let title = RwSignal::new(s(&sc, "defaultTitle"));
    let pending = RwSignal::new(false);
    let tasks = arr(&sc, "tasks");
    let n = tasks.len();
    let names = tasks.iter().map(|x| s(x, "title")).collect::<Vec<_>>().join(", ");
    let folder = sc["folderLabel"].as_str().map(|f| format!(" in Contracts › {f}")).unwrap_or_default();
    let signer = sc["signerName"].as_str().unwrap_or("the client").to_string();
    let submit = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        if pending.get_untracked() { return; }
        pending.set(true);
        let (id, nav) = (id.clone(), navigate.clone());
        spawn_local(async move {
            let r = call(t, format!("/api/contracts/{id}/change-request"), json!({ "title": title.get_untracked() })).await;
            pending.try_set(false);
            if let Some(r) = r { t.success("Change request drafted"); close.run(()); nav(&format!("/contracts/{}", s(&r, "id")), Default::default()); }
        });
    };
    view! {
        <Modal title="Raise change request".to_string() description=format!("{contract_title} · {}", boards.join(", ")) size="480" close=close>
            <form class="flex flex-col gap-4" on:submit=submit>
                <div><label class="label" for="cr-title">"Title"</label>
                    <input id="cr-title" class="input" maxlength="200" prop:value=move || title.get() on:input=move |e| title.set(event_target_value(&e)) /></div>
                <div class="rounded-xl bg-surface-2 p-4 flex flex-col gap-1">
                    <p class="text-xs leading-[1.5] text-muted">{format!("Out-of-scope work · from {wher}")}</p>
                    <p class="text-sm leading-[1.5]">{format!("{n} {} · {} logged · {names}", if n == 1 { "task" } else { "tasks" }, s(&sc, "totalHours"))}</p>
                </div>
                <div class="rounded-xl bg-surface-2 p-4 flex flex-col gap-1">
                    <p class="text-xs leading-[1.5] text-muted">{format!("Pricing · from {contract_title}")}</p>
                    <p class="text-sm leading-[1.5]">{s(&sc, "pricing")}</p>
                </div>
                <p class="text-xs leading-[1.5] text-muted">{format!("Creates a draft{folder} with these tasks as its schedule. You send it to {signer} to sign. Time on these tasks stays flagged until it’s signed.")}</p>
                <div class="flex justify-end gap-2">
                    <button type="button" class="btn-ghost" on:click=move |_| close.run(())>"Cancel"</button>
                    <button type="submit" class="btn-primary" disabled=move || pending.get()>{move || if pending.get() { "Creating…" } else { "Create draft" }}</button>
                </div>
            </form>
        </Modal>
    }
}

fn scope_banner(sc: Value, contract_title: String, contract_id: String) -> impl IntoView {
    let tasks = arr(&sc, "tasks");
    let boards: Vec<String> = arr(&sc, "boards").iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect();
    let n = tasks.len();
    let wher = if boards.len() == 1 { format!("the {} board", boards[0]) } else { format!("{} linked boards", boards.len()) };
    let show = RwSignal::new(false);
    let raise = RwSignal::new(false);
    let many = boards.len() > 1;
    let modal = {
        let (sc, ct, boards, wher) = (sc.clone(), contract_title.clone(), boards.clone(), wher.clone());
        move || raise.get().then(|| change_request_modal(sc.clone(), ct.clone(), contract_id.clone(), boards.clone(), wher.clone(), Callback::new(move |_| raise.set(false))))
    };
    view! {
        {modal}
        <div class="callout flex-col sm:flex-row" role="status">
            <div class="flex-1 min-w-0 flex gap-3">
                <Svg html=lucide(lucide::CLOCK, "size-[18px] shrink-0 mt-0.5 text-warning") />
                <div class="min-w-0">
                    <p class="font-semibold text-fg">{format!("{} logged on work outside this agreement’s scope", s(&sc, "totalHours"))}</p>
                    <p class="text-xs leading-[1.5] mt-0.5 max-w-[560px]">{format!("{n} {} on {wher} {} in the {contract_title} scope. Agree a change request before more time goes in.",
                        if n == 1 { "task" } else { "tasks" }, if n == 1 { "isn’t" } else { "aren’t" })}</p>
                    {move || show.get().then(|| view! {
                        <ul class="mt-2 flex flex-col gap-1" aria-label="Out-of-scope tasks">
                            {tasks.iter().map(|x| view! {
                                <li class="text-xs leading-[1.5] flex gap-2">
                                    <a href=format!("/boards/{}?task={}", s(x, "boardId"), s(x, "id")) class="text-brand-text hover:underline truncate">{s(x, "title")}</a>
                                    <span class="text-faint shrink-0">{format!("{}{}", if many { format!("{} · ", s(x, "boardName")) } else { String::new() }, s(x, "hours"))}</span>
                                </li>
                            }).collect_view()}
                        </ul>
                    })}
                </div>
            </div>
            <div class="flex items-center gap-2 shrink-0 self-start sm:self-center">
                <button type="button" class="btn-tonal btn-sm" aria-expanded=move || show.get().to_string() on:click=move |_| show.update(|v| *v = !*v)>
                    {move || if show.get() { "Hide tasks" } else { "View tasks" }}</button>
                <button type="button" class="btn-primary btn-sm" on:click=move |_| raise.set(true)>"Raise change request"</button>
            </div>
        </div>
    }
}
