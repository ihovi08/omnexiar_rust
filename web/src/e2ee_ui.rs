//! End-to-end encryption in the chat UI: opening messages and files with the keys in this browser, sealing what
//! is sent, delivery receipts, the passphrase dialog (set up / restore / start over), the chat's privacy panel
//! (safety number, verification, disappearing messages, recovery passphrase), notices and ticks.
use crate::api;
use crate::chat_icons::{self as ci, ic};
use crate::chat_parts::{file_url, Att, Msg, NavItem, PrevAtt, UserLite};
use crate::e2ee::{self, Cipher, Dec, FileMeta, Plain, Status};
use crate::e2ee_js as js;
use crate::projects::Modal;
use crate::ui::{toasts, Svg};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde::Deserialize;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

/// How a message is shown: plain (not encrypted), opened, waiting for its key, or unreadable here.
#[allow(dead_code)]
pub const PLAIN: u8 = 0;
pub const OPENED: u8 = 1;
pub const WAITING: u8 = 2;
pub const UNREADABLE: u8 = 3;

// ───────────── Global state ─────────────

thread_local! {
    static KEYS: Cell<Option<RwSignal<u32>>> = const { Cell::new(None) };
    static GATE: Cell<Option<RwSignal<bool>>> = const { Cell::new(None) };
    static ME: RefCell<String> = const { RefCell::new(String::new()) };
    /// Decrypted files' blob URLs, by attachment (reference-counted signals: they outlive the rows that show them).
    static BLOBS: RefCell<HashMap<String, ArcRwSignal<Option<String>>>> = RefCell::new(HashMap::new());
    /// Receipts already sent: message id → 1 delivered, 2 read.
    static ACKED: RefCell<HashMap<String, u8>> = RefCell::new(HashMap::new());
    static SYNCING: Cell<bool> = const { Cell::new(false) };
}

/// Bumps whenever the encryption status or the keys change (the chat re-opens waiting messages).
pub fn keys() -> RwSignal<u32> {
    KEYS.with(|k| match k.get() {
        Some(s) => s,
        None => {
            let s = RwSignal::new(0u32);
            k.set(Some(s));
            e2ee::subscribe(Rc::new(move || { s.try_update(|n| *n += 1); }));
            s
        }
    })
}
/// The passphrase dialog: open unless the person chose "Not now".
pub fn gate() -> RwSignal<bool> {
    // "Not now" holds for the rest of this browser session; the banner above the composer still offers it.
    GATE.with(|g| match g.get() { Some(s) => s, None => { let s = RwSignal::new(!js::session_flag(GATE_LATER)); g.set(Some(s)); s } })
}
const GATE_LATER: &str = "omx-e2ee-gate-later";
/// Closes the dialog and remembers it for this session.
fn not_now() { js::set_session_flag(GATE_LATER); gate().set(false); }
pub fn status() -> Status { keys().get(); e2ee::status() }

/// Starts the engine for the signed-in person (once) and hooks it to the live link. Called by the app shell.
pub fn shell_hooks() {
    // Made here, under the app shell (mounted once), so no screen that uses them owns (and later disposes) them.
    keys();
    gate();
    crate::live::on(move |name, d| match name {
        "e2ee:todevice" => want_keys(),
        // Someone sent a message in one of my chats: my browser has it, so it's delivered.
        "channel:activity" => {
            let me = ME.with_borrow(|m| m.clone());
            if d["fromId"].as_str() != Some(me.as_str()) && d["preview"]["e2ee"].is_object() {
                if let (Some(c), Some(id)) = (d["channelId"].as_str(), d["preview"]["id"].as_str()) { ack(c, vec![id.to_string()], vec![]); }
            }
        }
        _ => {}
    });
}
pub async fn boot(user: &str) -> Status {
    ME.with_borrow_mut(|m| *m = user.to_string());
    let s = e2ee::boot(user).await;
    keys().try_update(|n| *n += 1);
    s
}

/// Fetches this device's room keys in the background (once at a time).
pub fn want_keys() {
    if SYNCING.get() || !e2ee::ready() { return; }
    SYNCING.set(true);
    spawn_local(async move {
        let _ = e2ee::sync().await;
        SYNCING.set(false);
        keys().try_update(|n| *n += 1);
    });
}

// ───────────── Opening ─────────────

fn att_of(f: &FileMeta) -> Att {
    Att { id: f.id.clone(), name: f.name.clone(), mime: f.mime.clone(), kind: f.kind.clone(), size: f.size, duration_sec: f.duration_sec, key: Some(f.key.clone()), iv: Some(f.iv.clone()) }
}
fn meta_of(a: &Att) -> FileMeta {
    FileMeta { id: a.id.clone(), name: a.name.clone(), mime: a.mime.clone(), kind: a.kind.clone(), size: a.size, duration_sec: a.duration_sec, key: a.key.clone().unwrap_or_default(), iv: a.iv.clone().unwrap_or_default() }
}

/// Replaces an encrypted message's body and files with what it says (when this browser can open it).
pub fn reveal(m: &mut Msg) {
    let Some(c) = m.e2ee.clone() else { return };
    if m.deleted_at.is_some() { m.lock = OPENED; m.body.clear(); m.attachments.clear(); e2ee::index_drop(&m.id); return; }
    match e2ee::open_now(&m.id, &m.channel_id, &m.author.id, &c) {
        Dec::Ok(p) => {
            // On-device search: the server can't match encrypted text.
            e2ee::index_put(e2ee::Indexed {
                c: m.channel_id.clone(), id: m.id.clone(), a: m.author.name.clone(), at: m.created_at.clone(),
                exp: m.expires_at.clone(), r: m.parent_id.is_some(), t: p.body.clone(),
            });
            m.body = p.body;
            // Only files the server still has for this message (it can't add any: their keys are in the message).
            m.attachments = p.files.iter().filter(|f| m.attachments.iter().any(|a| a.id == f.id)).map(att_of).collect();
            m.lock = OPENED;
        }
        Dec::Missing => { m.body.clear(); m.attachments.clear(); m.lock = WAITING; }
        Dec::Unreadable => { m.body.clear(); m.attachments.clear(); m.lock = UNREADABLE; }
    }
}
/// Opens a list; asks for the missing keys once when some can't be opened yet.
pub fn reveal_all(list: &mut [Msg]) {
    for m in list.iter_mut() { reveal(m); }
    if list.iter().any(|m| m.lock == WAITING) { want_keys(); }
}
/// Opens messages that were waiting for keys (after keys arrived).
pub fn reopen(list: &mut [Msg]) -> bool {
    let mut changed = false;
    for m in list.iter_mut().filter(|m| m.lock == WAITING) { reveal(m); changed |= m.lock != WAITING; }
    changed
}

/// The chat list preview of an encrypted last message.
pub fn reveal_nav(n: &mut NavItem) {
    let Some(l) = n.last.as_mut() else { return };
    let Some(c) = l.e2ee.clone() else { return };
    let Some(id) = l.id.clone() else { return };
    match e2ee::open_now(&id, &n.id, &l.author_id, &c) {
        Dec::Ok(p) => {
            l.body = p.body;
            l.attachment = p.files.first().map(|f| PrevAtt { kind: f.kind.clone(), name: Some(f.name.clone()) });
            l.e2ee = None;
        }
        // Kept encrypted, so it opens once the keys are loaded or arrive.
        _ => l.body = "Encrypted message".into(),
    }
}

// ───────────── Sending ─────────────

/// People mentioned in a message (the server can't read it, so the browser says who to notify).
pub fn mentions(body: &str, users: &[UserLite]) -> Vec<String> {
    users.iter().filter(|u| body.contains(&format!("@{}", u.name))).map(|u| u.id.clone()).collect()
}

/// The request body for an encrypted message: empty `body`, the Megolm ciphertext and the mentions.
pub async fn sealed(cid: &str, body: &str, atts: &[Att], users: &[UserLite]) -> Result<Value, String> {
    if !e2ee::wait_ready().await { gate().set(true); return Err("Your encryption keys aren’t on this browser yet. Restore them to send messages.".into()); }
    let plain = Plain { v: 1, c: cid.to_string(), body: body.to_string(), files: atts.iter().map(meta_of).collect() };
    let c: Cipher = e2ee::encrypt(cid, &plain).await?;
    Ok(json!({ "body": "", "e2ee": c, "mentions": mentions(body, users) }))
}

fn kind_of(mime: &str) -> &'static str {
    if matches!(mime, "image/png" | "image/jpeg" | "image/gif" | "image/webp") { "IMAGE" } else if mime.starts_with("audio/") { "AUDIO" } else { "FILE" }
}

/// Encrypts a file in the browser (AES-256-GCM, a new key per file) and uploads only the ciphertext.
pub async fn upload(cid: &str, f: &web_sys::File) -> Result<Att, String> {
    let data = js::file_bytes(f).await.map_err(|e| js::err_text(&e))?;
    let (ct, key, iv) = e2ee::seal_file(&data).await?;
    let enc = js::file_from(&ct, "encrypted.bin", "application/octet-stream").map_err(|e| js::err_text(&e))?;
    let mut a: Att = api::post_file(&format!("/api/chat/upload?channelId={cid}&e2ee=1"), &enc, "encrypted.bin").await
        .map_err(|e| if e.error.is_empty() { "Upload failed. Check your connection and try again.".to_string() } else { e.error })?;
    let mime = f.type_();
    a.name = f.name();
    a.kind = kind_of(&mime).into();
    a.mime = if mime.is_empty() { "application/octet-stream".into() } else { mime };
    a.size = data.len() as i64;
    a.key = Some(key);
    a.iv = Some(iv);
    Ok(a)
}

// ───────────── Encrypted files on screen ─────────────

/// Where to load an attachment from: the file URL, or (encrypted) a blob URL of the bytes decrypted here.
pub fn att_src(a: &Att, download: bool) -> impl Fn() -> Option<String> + Clone + Send + Sync + 'static {
    let plain = (a.key.is_none() || a.iv.is_none()).then(|| file_url(&a.id, download));
    let sig = a.key.clone().zip(a.iv.clone()).map(|(key, iv)| {
        let (id, mime) = (a.id.clone(), a.mime.clone());
        BLOBS.with_borrow_mut(|b| b.entry(id.clone()).or_insert_with(|| {
            let s = ArcRwSignal::new(None::<String>);
            let s2 = s.clone();
            spawn_local(async move {
                let Ok(r) = gloo_net::http::Request::get(&file_url(&id, false)).send().await else { return };
                let Ok(bytes) = r.binary().await else { return };
                if let Ok(data) = e2ee::open_file(&bytes, &key, &iv).await { if let Ok(u) = js::blob_url(&data, &mime) { s2.set(Some(u)); } }
            });
            s
        }).clone())
    });
    move || match (&plain, &sig) { (Some(u), _) => Some(u.clone()), (None, Some(s)) => s.get(), _ => None }
}

// ───────────── Receipts ─────────────

/// Tells the authors that messages reached this browser (delivered) or were seen (read). Each once.
pub fn ack(cid: &str, delivered: Vec<String>, read: Vec<String>) {
    let (d, r) = ACKED.with_borrow_mut(|a| {
        let r: Vec<String> = read.into_iter().filter(|id| a.get(id).copied().unwrap_or(0) < 2).collect();
        let d: Vec<String> = delivered.into_iter().filter(|id| a.get(id).copied().unwrap_or(0) < 1 && !r.contains(id)).collect();
        for id in &d { a.insert(id.clone(), 1); }
        for id in &r { a.insert(id.clone(), 2); }
        (d, r)
    });
    if d.is_empty() && r.is_empty() { return; }
    let cid = cid.to_string();
    spawn_local(async move {
        let mut all = d.clone();
        all.extend(r.iter().cloned());
        if api::post::<Value, _>("/api/e2ee/receipts", &json!({ "channelId": cid, "delivered": all, "read": r })).await.is_err() {
            ACKED.with_borrow_mut(|a| for id in d.iter().chain(r.iter()) { a.remove(id); });
        }
    });
}

// ───────────── Small pieces ─────────────

const TICK: &str = r##"<svg viewBox="0 0 16 12" width="16" height="12" fill="none" aria-hidden="true" class="%C"><path d="M3 6.5 6 9.5l6.5-7.5" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" /></svg>"##;
const TICKS_READ: &str = r##"<svg viewBox="0 0 20 12" width="20" height="12" aria-hidden="true" class="%C"><circle cx="6" cy="6" r="5.5" fill="currentColor" /><circle cx="14" cy="6" r="5.5" fill="currentColor" /><path d="M3.6 6.2 5.3 7.9 8.4 4.4M11.6 6.2l1.7 1.7 3.1-3.5" fill="none" stroke="var(--color-brand)" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" /></svg>"##;

/// Sent (one tick), delivered (two ticks), read (two filled ticks).
pub fn ticks(state: &str, on_brand: bool) -> impl IntoView {
    let tone = if on_brand { "text-white/75" } else { "text-faint" };
    let (svg, cls, label) = match state {
        "read" => (TICKS_READ, if on_brand { "w-[18px] text-white" } else { "w-[18px] text-brand-text" }, "Read"),
        "delivered" => (ci::READ_TICKS, "w-3.5", "Delivered"),
        _ => (TICK, "w-3.5", "Sent"),
    };
    view! { <span class=format!("inline-flex items-center {tone}") role="img" aria-label=label title=label data-receipt=state.to_string()><Svg html=ic(svg, cls) /></span> }
}

/// The small lock next to a chat's name.
pub fn lock_icon(class: &'static str) -> impl IntoView {
    view! { <span class="contents" role="img" aria-label="End-to-end encrypted" title="End-to-end encrypted"><Svg html=ic(ci::L_LOCK, class) /></span> }
}

pub fn timer_label(sec: i64) -> String {
    match sec {
        0 => "Off".into(),
        s if s < 60 => format!("{s} seconds"),
        300 => "5 minutes".into(),
        3600 => "1 hour".into(),
        86400 => "1 day".into(),
        604800 => "1 week".into(),
        2419200 => "4 weeks".into(),
        s if s % 86400 == 0 => format!("{} days", s / 86400),
        s if s % 3600 == 0 => format!("{} hours", s / 3600),
        s => format!("{} minutes", s / 60),
    }
}
pub fn timer_short(sec: i64) -> String {
    match sec { s if s < 60 => format!("{s}s"), s if s < 3600 => format!("{}m", s / 60), s if s < 86400 => format!("{}h", s / 3600), s if s < 604800 => format!("{}d", s / 86400), s => format!("{}w", s / 604800) }
}

#[derive(Clone, Deserialize, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Notice { pub id: String, pub kind: String, pub user_id: Option<String>, pub user_name: String, pub timer_sec: Option<i64>, pub created_at: String }

/// "<Name>'s security keys changed" and disappearing-message changes, in the conversation.
pub fn notice_row(n: &Notice, me: &str) -> impl IntoView {
    let who = if n.user_id.as_deref() == Some(me) { "You".to_string() } else { n.user_name.clone() };
    let (icon, text) = match n.kind.as_str() {
        "KEYS" if who == "You" => (ci::L_SHIELD_CHECK, "Your security keys changed".to_string()),
        "KEYS" => (ci::L_SHIELD_CHECK, format!("{who}’s security keys changed")),
        _ => match n.timer_sec.unwrap_or(0) {
            0 => (ci::CLOCK_FILL, format!("{who} turned off disappearing messages")),
            s => (ci::CLOCK_FILL, format!("{who} set disappearing messages to {}", timer_label(s))),
        },
    };
    view! {
        <div class="flex justify-center py-2" role="note" data-notice=n.kind.clone()>
            <span class="max-w-full px-3 py-1 rounded-full bg-surface-2 text-xs leading-[1.5] text-muted flex items-center gap-1.5">
                <Svg html=ic(icon, "size-3.5 shrink-0 text-subtle") /><span class="truncate">{text}</span><span class="text-faint tabular-nums">{crate::ui::hh_mm(&n.created_at)}</span>
            </span>
        </div>
    }
}

// ───────────── The recovery key dialog ─────────────

/// Downloads `text` as a small text file.
fn download_text(name: &str, text: &str) {
    use wasm_bindgen::JsCast;
    let doc = document();
    let Ok(a) = doc.create_element("a") else { return };
    let href = format!("data:text/plain;charset=utf-8,{}", js_sys::encode_uri_component(text));
    let _ = a.set_attribute("href", &href);
    let _ = a.set_attribute("download", name);
    if let Ok(a) = a.dyn_into::<web_sys::HtmlElement>() { a.click(); }
}

/// Copies `text` to the clipboard (where the browser allows it).
fn copy_text(text: &str) -> bool {
    use wasm_bindgen::{JsCast, JsValue};
    let get = |o: &JsValue, k: &str| js_sys::Reflect::get(o, &JsValue::from_str(k)).unwrap_or(JsValue::UNDEFINED);
    let nav = get(&window().into(), "navigator");
    let clip = get(&nav, "clipboard");
    match get(&clip, "writeText").dyn_into::<js_sys::Function>() { Ok(f) => f.call1(&clip, &JsValue::from_str(text)).is_ok(), Err(_) => false }
}

/// The recovery key, shown once: copy, download, and confirm it's saved before closing.
#[component]
fn KeyReveal(key: String, done: Callback<()>) -> impl IntoView {
    let t = toasts();
    let saved = RwSignal::new(false);
    let key = StoredValue::new(key);
    view! {
        <div class="space-y-4" data-e2ee-key="">
            <p class="text-sm leading-[1.5] text-muted">"This is your recovery key. You need it to read your chats on another device or after clearing this browser. It’s shown only once and nobody can recover it for you."</p>
            <p class="rounded-lg bg-surface-2 px-4 py-3 font-mono text-base leading-[1.6] tracking-wider text-fg text-center select-all break-all" aria-label="Recovery key" data-recovery-key=key.get_value()>{key.get_value()}</p>
            <div class="flex flex-wrap gap-2">
                <button type="button" class="btn-secondary btn-sm" on:click=move |_| if copy_text(&key.get_value()) { t.success("Recovery key copied."); } else { t.error("Couldn’t copy. Select the key and copy it."); }>"Copy"</button>
                <button type="button" class="btn-secondary btn-sm" on:click=move |_| download_text("omnexiar-recovery-key.txt", &format!("Omnexiar chat recovery key\n\n{}\n\nKeep this somewhere safe, such as a password manager. You need it to read your chats on a new device.\n", key.get_value()))>"Download"</button>
            </div>
            <label class="flex items-start gap-2 text-sm leading-[1.5] cursor-pointer">
                <input type="checkbox" class="mt-1 size-4 accent-brand" prop:checked=saved on:change=move |e| saved.set(event_target_checked(&e)) />
                <span>"I’ve saved my recovery key somewhere safe"</span>
            </label>
            <div class="flex justify-end">
                <button type="button" class="btn-primary btn-sm" disabled=move || !saved.get() on:click=move |_| done.run(())>"Done"</button>
            </div>
        </div>
    }
}

/// Makes a new recovery key for the keys in this browser, backs them up with it and shows it once.
/// `replaces`: a key or passphrase exists already and stops working.
#[component]
fn NewKey(replaces: bool, done: Callback<()>) -> impl IntoView {
    let key = RwSignal::new(None::<String>);
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let make = move || {
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            let k = e2ee::new_recovery_key();
            match e2ee::change_passphrase(&k).await {
                Ok(()) => { keys().try_update(|n| *n += 1); key.try_set(Some(k)); }
                Err(e) => { error.try_set(Some(e)); }
            }
            busy.try_set(false);
        });
    };
    if !replaces { make(); }
    view! {
        {move || match key.get() {
            Some(k) => view! { <KeyReveal key=k done=done /> }.into_any(),
            None if replaces && !busy.get() => view! {
                <div class="space-y-4">
                    <p class="text-sm leading-[1.5] text-muted">"A new recovery key replaces your current one. The old key (or passphrase) stops working."</p>
                    {move || error.get().map(|e| view! { <p class="text-xs leading-[1.5] text-delayed" role="alert">{e}</p> })}
                    <div class="flex justify-end gap-3">
                        <button type="button" class="btn-ghost btn-sm" on:click=move |_| done.run(())>"Cancel"</button>
                        <button type="button" class="btn-primary btn-sm" on:click=move |_| make()>"Create new key"</button>
                    </div>
                </div>
            }.into_any(),
            None => view! {
                <div class="space-y-3">
                    <p class="text-sm leading-[1.5] text-muted">{move || if busy.get() { "Creating your recovery key…" } else { "" }}</p>
                    {move || error.get().map(|e| view! { <p class="text-xs leading-[1.5] text-delayed" role="alert">{e}</p> })}
                    {move || error.get().is_some().then(|| view! { <div class="flex justify-end gap-3"><button type="button" class="btn-ghost btn-sm" on:click=move |_| done.run(())>"Close"</button><button type="button" class="btn-primary btn-sm" on:click=move |_| make()>"Try again"</button></div> })}
                </div>
            }.into_any(),
        }}
    }
}

/// Set up (first time), restore (new or cleared browser) or start over. Shown in the chat until encryption is ready,
/// and after setting up until the new recovery key has been saved.
#[component]
pub fn Gate(me: String) -> impl IntoView {
    let typed = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let fresh = RwSignal::new(false);
    let reveal = RwSignal::new(None::<String>);
    let me = StoredValue::new(me);
    let t = toasts();
    let st = Memo::new(move |_| status());
    let shown = move || reveal.get().is_some() || (gate().get() && matches!(st.get(), Status::NeedsSetup | Status::NeedsRestore | Status::Unsupported(_)));
    // New keys for this browser, backed up with a new recovery key that is then shown once.
    let create = move || {
        if busy.get_untracked() { return; }
        busy.set(true);
        error.set(None);
        let reset = fresh.get_untracked() || st.get_untracked() == Status::NeedsRestore;
        spawn_local(async move {
            let k = e2ee::new_recovery_key();
            let r = e2ee::setup(&me.get_value(), &k, reset).await;
            busy.try_set(false);
            match r {
                Ok(()) => { fresh.try_set(false); keys().try_update(|n| *n += 1); reveal.try_set(Some(k)); }
                Err(e) => { error.try_set(Some(e)); }
            }
        });
    };
    let restore = move || {
        if busy.get_untracked() { return; }
        let k = typed.get_untracked();
        if k.trim().is_empty() { error.set(Some("Enter your recovery key.".into())); return; }
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            let r = e2ee::restore(&me.get_value(), k.trim()).await;
            busy.try_set(false);
            match r {
                Ok(()) => { typed.try_set(String::new()); keys().try_update(|n| *n += 1); t.success("Your messages are restored."); }
                Err(e) => { error.try_set(Some(e)); }
            }
        });
    };
    let note = |text: &'static str| view! {
        <div class="flex items-start gap-3 rounded-lg bg-brand-subtle px-3 py-2.5">
            <Svg html=ic(ci::L_LOCK, "size-4 shrink-0 mt-0.5 text-brand-text") />
            <p class="text-xs leading-[1.5] text-muted">{text}</p>
        </div>
    };
    let buttons = "flex flex-wrap items-center gap-2 pt-1 max-sm:flex-col-reverse max-sm:items-stretch";
    view! {
        <Show when=shown>
            {move || {
                if let Some(k) = reveal.get() {
                    return view! {
                        <Modal title="Save your recovery key".to_string() size="480" close=Callback::new(move |_| {})>
                            <KeyReveal key=k done=Callback::new(move |_| { reveal.set(None); t.success("End-to-end encryption is on."); }) />
                        </Modal>
                    }.into_any();
                }
                let s = st.get();
                let backup = e2ee::server_backup();
                let title = match (&s, fresh.get()) {
                    (Status::Unsupported(_), _) => "Encryption isn’t available here",
                    (_, true) => "Start over with new keys",
                    (Status::NeedsSetup, _) => "Turn on end-to-end encryption",
                    _ if backup => "Restore your messages",
                    _ => "Your keys are in another browser",
                };
                let body = match (s.clone(), fresh.get()) {
                    (Status::Unsupported(why), _) => view! {
                        <p class="text-sm leading-[1.5] text-muted">{why}</p>
                        <p class="text-sm leading-[1.5] text-muted mt-2">"Open Omnexiar in a regular (not private) window of a current browser to read and send messages."</p>
                    }.into_any(),
                    // First time, or starting over: one button, then the recovery key.
                    (st2, f) if f || st2 == Status::NeedsSetup => view! {
                        <div class="space-y-4" data-e2ee-gate="setup">
                            {if f { note("New keys replace your old ones. Messages sent before now can’t be read on this browser, and everyone in your chats sees that your security keys changed.") }
                             else { note("Only the people in a chat can read its messages and files: they’re encrypted on this device. Next you get a recovery key to read them on other devices.") }}
                            {move || error.get().map(|e| view! { <p class="text-xs leading-[1.5] text-delayed" role="alert">{e}</p> })}
                            <div class=buttons>
                                {f.then(|| view! { <button type="button" class="btn-ghost btn-sm" on:click=move |_| { fresh.set(false); error.set(None); }>"Back"</button> })}
                                <span class="flex-1 max-sm:hidden"></span>
                                <button type="button" class="btn-ghost btn-sm" on:click=move |_| not_now()>"Not now"</button>
                                <button type="button" class="btn-primary btn-sm" disabled=move || busy.get() on:click=move |_| create()>
                                    {move || if busy.get() { "Working…" } else if f { "Replace my keys" } else { "Turn on encryption" }}
                                </button>
                            </div>
                        </div>
                    }.into_any(),
                    // A backup exists: the recovery key (or an earlier passphrase) opens it.
                    _ if backup => view! {
                        <form class="space-y-4" on:submit=move |e| { e.prevent_default(); restore(); } data-e2ee-gate="restore">
                            {note("This browser doesn’t have your encryption keys yet. Enter the recovery key you saved to read your messages here.")}
                            <label class="block space-y-1.5" for="e2ee-key">
                                <span class="block text-xs leading-[1.5] text-muted">"Recovery key"</span>
                                <input id="e2ee-key" type="text" class="input font-mono tracking-wider" autocomplete="off" autocapitalize="characters" spellcheck="false" placeholder="XXXX-XXXX-XXXX-XXXX-XXXX-XXXX"
                                    prop:value=typed on:input=move |e| typed.set(event_target_value(&e)) />
                                <span class="block text-xs leading-[1.5] text-faint">"Set a recovery passphrase before? Enter it here instead."</span>
                            </label>
                            {move || error.get().map(|e| view! { <p class="text-xs leading-[1.5] text-delayed" role="alert">{e}</p> })}
                            <div class=buttons>
                                <button type="button" class="btn-ghost btn-sm" on:click=move |_| { fresh.set(true); error.set(None); }>"Lost it? Start over"</button>
                                <span class="flex-1 max-sm:hidden"></span>
                                <button type="button" class="btn-ghost btn-sm" on:click=move |_| not_now()>"Not now"</button>
                                <button type="submit" class="btn-primary btn-sm" disabled=move || busy.get()>{move || if busy.get() { "Working…" } else { "Restore" }}</button>
                            </div>
                        </form>
                    }.into_any(),
                    // Keys exist only in another browser and were never backed up.
                    _ => view! {
                        <div class="space-y-4" data-e2ee-gate="elsewhere">
                            {note("Your encryption keys are only in the browser where you first used chat, and they haven’t been backed up yet. Open chat there and save your recovery key, then enter it here.")}
                            <p class="text-xs leading-[1.5] text-muted">"No access to that browser? Start over here. Messages sent before now can’t be read on this browser."</p>
                            <div class=buttons>
                                <button type="button" class="btn-ghost btn-sm" on:click=move |_| { fresh.set(true); error.set(None); }>"Start over here"</button>
                                <span class="flex-1 max-sm:hidden"></span>
                                <button type="button" class="btn-primary btn-sm" on:click=move |_| not_now()>"OK"</button>
                            </div>
                        </div>
                    }.into_any(),
                };
                view! { <Modal title=title.to_string() size="480" close=Callback::new(move |_| not_now())>{body}</Modal> }.into_any()
            }}
        </Show>
    }
}

/// Above the composer while this browser can't encrypt yet.
#[component]
pub fn SetupBanner() -> impl IntoView {
    let st = Memo::new(move |_| status());
    // Whether a recovery key is saved changes without the status changing.
    let saved = Memo::new(move |_| { keys().get(); e2ee::has_passphrase() });
    view! {
        {move || match st.get() {
            Status::Ready if !saved.get() => Some(view! { <KeyNudge /> }.into_any()),
            Status::Ready | Status::Loading => None,
            s => Some(view! {
                <div class="px-4 sm:px-6 pt-1">
                    <div class="mx-auto w-full max-w-[760px] rounded-xl bg-surface-2 px-3 py-2 flex items-center gap-2" role="note">
                        <Svg html=ic(ci::L_LOCK, "size-3.5 shrink-0 text-brand-text") />
                        <p class="flex-1 text-xs leading-[1.5] text-muted">{if s == Status::NeedsSetup { "Turn on end-to-end encryption to send messages." } else { "Restore your encryption keys to read and send messages." }}</p>
                        <button class="btn-secondary btn-sm" on:click=move |_| gate().set(true)>{if s == Status::NeedsSetup { "Turn on" } else { "Restore" }}</button>
                    </div>
                </div>
            }.into_any()),
        }}
    }
}

/// Keys made automatically aren't backed up until the person saves a recovery key: a reminder, and once per
/// session the dialog itself.
#[component]
fn KeyNudge() -> impl IntoView {
    let open = RwSignal::new(!js::session_flag("omx-e2ee-key-asked"));
    js::set_session_flag("omx-e2ee-key-asked");
    let later = RwSignal::new(js::session_flag("omx-e2ee-nudge-later"));
    view! {
        <Show when=move || !later.get()>
            <div class="px-4 sm:px-6 pt-1">
                <div class="mx-auto w-full max-w-[760px] rounded-xl bg-surface-2 px-3 py-2 flex items-center gap-2" role="note" data-e2ee-nudge="">
                    <Svg html=ic(ci::L_SHIELD_CHECK, "size-3.5 shrink-0 text-brand-text") />
                    <p class="flex-1 text-xs leading-[1.5] text-muted">"Chats are end-to-end encrypted. Save a recovery key so you can read them on another device."</p>
                    <button class="btn-ghost btn-sm" on:click=move |_| { js::set_session_flag("omx-e2ee-nudge-later"); later.set(true); }>"Later"</button>
                    <button class="btn-secondary btn-sm" on:click=move |_| open.set(true)>"Save recovery key"</button>
                </div>
            </div>
        </Show>
        <Show when=move || open.get()>
            <Modal title="Save your recovery key".to_string() size="480" close=Callback::new(move |_| open.set(false))>
                <NewKey replaces=false done=Callback::new(move |_| open.set(false)) />
            </Modal>
        </Show>
    }
}

// ───────────── The privacy panel ─────────────

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChanE2ee { timer_sec: i64, timer_options: Vec<i64> }

/// Chat info: encryption, disappearing messages, the safety number (direct messages) and the recovery passphrase.
#[component]
pub fn PrivacyPanel(channel_id: String, other: Option<(String, String)>, timer: RwSignal<i64>, close: Callback<()>) -> impl IntoView {
    let t = toasts();
    let options = RwSignal::new(Vec::<i64>::new());
    let cid = StoredValue::new(channel_id);
    spawn_local(async move {
        if let Ok(c) = api::get::<ChanE2ee>(&format!("/api/e2ee/channels/{}", cid.get_value())).await { options.try_set(c.timer_options); timer.try_set(c.timer_sec); }
    });
    let set_timer = move |sec: i64| {
        let old = timer.get_untracked();
        timer.set(sec);
        spawn_local(async move {
            if let Err(e) = api::post::<Value, _>(&format!("/api/e2ee/channels/{}/timer", cid.get_value()), &json!({ "sec": sec })).await { timer.try_set(old); t.error(e.error); }
        });
    };
    // Safety number (direct messages): both identity keys.
    let number = RwSignal::new(None::<Result<String, String>>);
    let their = RwSignal::new(None::<e2ee::UserKeys>);
    let verified = RwSignal::new(false);
    let was = RwSignal::new(false);
    let other2 = StoredValue::new(other.clone());
    if let Some((uid, _)) = other.clone() {
        spawn_local(async move {
            let r = async {
                let mine = e2ee::my_identity().ok_or("Set up encryption first.".to_string())?;
                let me = e2ee::my_user().unwrap_or_default();
                let k = e2ee::query(std::slice::from_ref(&uid)).await?;
                let u = k.get(&uid).cloned().ok_or("They haven’t set up encryption yet.".to_string())?;
                let theirs = u.identity.clone().ok_or("They haven’t set up encryption yet.".to_string())?;
                verified.try_set(e2ee::is_verified(&uid, &u));
                was.try_set(e2ee::was_verified(&uid));
                their.try_set(Some(u));
                e2ee::safety_number(&me, &mine, &uid, &theirs).await
            }.await;
            number.try_set(Some(r));
        });
    }
    let mark = move |on: bool| {
        let Some((uid, _)) = other2.get_value() else { return };
        let k = their.get_untracked();
        spawn_local(async move {
            let _ = e2ee::set_verified(&uid, if on { k.as_ref() } else { None }).await;
            verified.try_set(on);
            was.try_set(on);
        });
    };
    let changing = RwSignal::new(false);
    let name = other.as_ref().map(|o| o.1.clone()).unwrap_or_default();
    let name2 = name.clone();
    view! {
        <aside aria-label="Privacy and security" class="w-full md:w-[360px] shrink-0 border-l border-line bg-surface flex flex-col fixed inset-0 md:static z-40 max-md:bg-ink">
            <header class="border-b border-line px-4 py-[18px] flex items-center gap-2">
                <p class="flex-1 text-xs leading-[1.3] font-medium">"Privacy and security"</p>
                <button class="size-11 -m-2 grid place-items-center rounded-full hover:bg-surface-2" on:click=move |_| close.run(()) aria-label="Close privacy and security">
                    <Svg html=ic(ci::XCIRCLE_FILL, "size-4 text-fg") /></button>
            </header>
            <div class="flex-1 overflow-y-auto p-4 flex flex-col gap-5">
                <section class="flex items-start gap-3">
                    <span class="size-9 shrink-0 rounded-full bg-brand-subtle grid place-items-center"><Svg html=ic(ci::L_LOCK, "size-4 text-brand-text") /></span>
                    <div>
                        <h3 class="text-sm font-semibold leading-[1.5]">"End-to-end encrypted"</h3>
                        <p class="text-xs leading-[1.5] text-muted">"Messages and files here are encrypted on each person’s device. Omnexiar’s servers store only ciphertext and can’t read them."</p>
                    </div>
                </section>
                <section class="space-y-1.5">
                    <label for="e2ee-timer" class="block text-sm font-semibold leading-[1.5]">"Disappearing messages"</label>
                    <p class="text-xs leading-[1.5] text-muted">"New messages disappear for everyone after this time."</p>
                    <select id="e2ee-timer" class="input" on:change=move |e| set_timer(event_target_value(&e).parse().unwrap_or(0))
                        prop:value=move || timer.get().to_string()>
                        {move || { let mut o = options.get(); if o.is_empty() { o = vec![0]; } o.into_iter().map(|s| view! { <option value=s.to_string() selected=move || timer.get() == s>{timer_label(s)}</option> }).collect_view() }}
                    </select>
                </section>
                {other.clone().map(|_| view! {
                    <section class="space-y-2" aria-label="Safety number">
                        <div class="flex items-center gap-2">
                            <h3 class="flex-1 text-sm font-semibold leading-[1.5]">"Safety number"</h3>
                            {move || if verified.get() {
                                view! { <span class="tag-done font-medium leading-[1.3] flex items-center gap-1" data-verified="true"><Svg html=ic(ci::L_SHIELD_CHECK, "size-3") />"Verified"</span> }.into_any()
                            } else {
                                view! { <span class="tag-new font-medium leading-[1.3]" data-verified="false">"Not verified"</span> }.into_any()
                            }}
                        </div>
                        {move || (was.get() && !verified.get()).then(|| view! { <p class="text-xs leading-[1.5] text-warning" role="alert">{format!("{name2}’s security keys changed since you verified them. Compare the new safety number.")}</p> })}
                        {move || match number.get() {
                            None => view! { <crate::ui::Loader size=32 min_h="92px" /> }.into_any(),
                            Some(Err(e)) => view! { <p class="text-xs leading-[1.5] text-muted">{e}</p> }.into_any(),
                            Some(Ok(n)) => view! {
                                <div class="grid grid-cols-4 gap-x-3 gap-y-1.5 rounded-lg bg-surface-2 px-4 py-3 font-mono text-sm tabular-nums tracking-wider text-fg" data-safety-number=n.clone() aria-label="Safety number">
                                    {e2ee::groups(&n).into_iter().map(|g| view! { <span>{g}</span> }).collect_view()}
                                </div>
                            }.into_any(),
                        }}
                        <p class="text-xs leading-[1.5] text-muted">{format!("Compare these numbers with {name} in person or on a call. If they match, nobody is listening in.")}</p>
                        {move || matches!(number.get(), Some(Ok(_))).then(|| if verified.get() {
                            view! { <button class="btn-secondary btn-sm" on:click=move |_| mark(false)>"Clear verification"</button> }.into_any()
                        } else {
                            view! { <button class="btn-primary btn-sm" on:click=move |_| mark(true)>"Mark as verified"</button> }.into_any()
                        })}
                    </section>
                })}
                <section class="space-y-2">
                    <h3 class="text-sm font-semibold leading-[1.5]">"Recovery key"</h3>
                    <p class="text-xs leading-[1.5] text-muted">{move || { keys().get(); if !matches!(e2ee::status(), Status::Ready) { "This browser doesn’t have your keys yet. Restore them to read and send messages here." } else if e2ee::has_passphrase() { "Saved. It unlocks your encrypted key backup on a new device." } else { "Not saved yet: without it, your messages can only be read in this browser." } }}</p>
                    {move || if !matches!({ keys().get(); e2ee::status() }, Status::Ready) { view! { <button class="btn-secondary btn-sm" on:click=move |_| gate().set(true)>"Restore"</button> }.into_any() }
                        else { view! { <button class="btn-secondary btn-sm" on:click=move |_| changing.set(true)>{if e2ee::has_passphrase() { "Create a new recovery key" } else { "Save recovery key" }}</button> }.into_any() }}
                    <Show when=move || changing.get()>
                        <Modal title="Recovery key".to_string() size="480" close=Callback::new(move |_| changing.set(false))>
                            <NewKey replaces=e2ee::has_passphrase() done=Callback::new(move |_| changing.set(false)) />
                        </Modal>
                    </Show>
                </section>
                <p class="text-xs leading-[1.5] text-faint">{move || { keys().get(); e2ee::my_device().map(|d| format!("This browser: {d}")).unwrap_or_default() }}</p>
            </div>
        </aside>
    }
}
