//! Chat (src/app/(app)/chat and src/components/chat/ChatView.tsx): the desktop messenger. Live updates come through
//! the live link (live.rs); polling (the open chat every 3 s, the chat list every 10 s, paused while the tab is
//! hidden) stays as the fallback and slows down while the link is up.
use crate::api;
use crate::chat_icons::{self as ci, ic};
use crate::chat_parts::*;
use crate::e2ee_ui::{self as eu, Notice};
use crate::ui::{self, toasts, Svg};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::{use_navigate, use_params_map};
use leptos_router::NavigateOptions;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::time::Duration;
use wasm_bindgen::JsCast;

const EMPTY_PRIMARY: &str = "inline-flex items-center justify-center h-control px-4 rounded-full bg-brand text-white text-xs leading-[1.3] font-medium hover:bg-brand-600";
const EMPTY_GHOST: &str = "inline-flex items-center justify-center h-control px-4 rounded-full text-brand-text text-xs leading-[1.3] font-medium hover:bg-surface-2";


fn skeleton() -> impl IntoView {
    view! { <div class="h-full flex"><crate::ui::Loader size=56 min_h="100%" class="flex-1" /></div> }
}

/// /chat: opens the first chat (#announcements, created on first visit).
#[component]
pub fn ChatIndex() -> impl IntoView {
    let error = RwSignal::new(None::<api::ApiErr>);
    let navigate = use_navigate();
    // The chat to open is usually known from before: go there at once (a different answer moves on, if still here).
    let here = StoredValue::new(());
    api::load::<Value>("/api/chat", move |r| match r {
        Ok(v) => {
            if here.try_get_value().is_none() { return; }
            let id = v["id"].as_str().unwrap_or_default().to_string();
            navigate(&format!("/chat/{id}"), NavigateOptions { replace: true, ..Default::default() });
        }
        Err(e) => { error.try_set(Some(e)); }
    });
    move || match error.get() {
        None => skeleton().into_any(),
        Some(e) if e.status == 404 => not_found().into_any(),
        Some(e) => view! { <div class="page">{recovery("error", ci::XCIRCLE_FILL, "Couldn’t open chat".into(), Some(e.error), None)}</div> }.into_any(),
    }
}

// ───────────── Switching chats ─────────────
// Chats opened (or pointed at) in this tab are kept here, so going back to one shows it at once while a poll catches
// it up, as a desktop messenger does. A chat that isn't here yet keeps the current one on screen until it arrives.
// Cleared on sign-out (an expired session reloads the page anyway).
thread_local! {
    static PAGES: std::cell::RefCell<HashMap<String, Page>> = Default::default();
    static LOADING: std::cell::RefCell<HashSet<String>> = Default::default();
    static NAV_SCROLL: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
    static FILTER: std::cell::Cell<&'static str> = const { std::cell::Cell::new("all") };
}

/// Forgets the chats kept for quick switching (sign-out).
pub fn forget() {
    PAGES.with(|m| m.borrow_mut().clear());
    NAV_SCROLL.with(|c| c.set(0));
    FILTER.with(|c| c.set("all"));
}

fn kept(id: &str) -> Option<Page> { PAGES.with(|m| m.borrow().get(id).cloned()) }

async fn load(id: &str) -> Result<Page, api::ApiErr> {
    let r = api::get::<Page>(&format!("/api/chat/channels/{id}")).await;
    if let Ok(p) = &r { PAGES.with(|m| m.borrow_mut().insert(id.to_string(), p.clone())); }
    r
}

/// Loads a chat in the background before it is opened (pointer over its row, the first few in the list, or the one
/// /chat opens, warmed with the other screens).
pub(crate) fn preload(id: String) {
    if kept(&id).is_some() || !LOADING.with(|l| l.borrow_mut().insert(id.clone())) { return; }
    spawn_local(async move {
        let _ = load(&id).await;
        LOADING.with(|l| l.borrow_mut().remove(&id));
    });
}

/// /chat/:id: one chat at a time; switching shows the next chat as soon as it is here, with nothing blanked between.
#[component]
pub fn ChatRoute() -> impl IntoView {
    let params = use_params_map();
    let id = Memo::new(move |_| params.read().get("id").unwrap_or_default());
    let shown = RwSignal::new(None::<(String, Result<Page, api::ApiErr>)>);
    Effect::new(move |_| {
        let want = id.get();
        if shown.with_untracked(|s| s.as_ref().is_some_and(|(i, _)| *i == want)) { return; }
        if let Some(p) = kept(&want) { shown.set(Some((want, Ok(p)))); return; }
        spawn_local(async move {
            let r = load(&want).await;
            if id.try_get_untracked().as_deref() == Some(want.as_str()) { shown.try_set(Some((want, r))); }
        });
    });
    let key = Memo::new(move |_| shown.with(|s| s.as_ref().map(|(i, r)| (i.clone(), r.is_ok()))));
    move || match key.get() {
        None => skeleton().into_any(),
        Some(_) => match shown.get_untracked().map(|(_, r)| r) {
            Some(Ok(p)) => view! { <Chat p=p /> }.into_any(),
            Some(Err(e)) if e.status == 404 => not_found().into_any(),
            Some(Err(e)) => view! { <div class="page">{recovery("error", ci::XCIRCLE_FILL, "Couldn’t open this chat".into(), Some(e.error), None)}</div> }.into_any(),
            None => skeleton().into_any(),
        },
    }
}

// ───────────── State ─────────────

#[derive(Clone, PartialEq)]
enum UpSt { Uploading, Done(Att), Error(String) }
#[derive(Clone, PartialEq)]
struct Up { key: u32, name: String, size: i64, mime: String, status: UpSt }
#[derive(Clone, PartialEq)]
struct Out { temp: u32, body: String, keys: Vec<u32>, card: Option<Card>, status: &'static str, error: String }

#[derive(Clone, Copy)]
struct S {
    cid: StoredValue<String>,
    me: StoredValue<MeLite>,
    users: StoredValue<Vec<UserLite>>,
    messages: RwSignal<Vec<Msg>>,
    thread: RwSignal<Option<Thread>>,
    cards: Cards,
    hidden_ids: RwSignal<HashSet<String>>,
    lightbox: RwSignal<Option<(Vec<Att>, usize)>>,
    panel: RwSignal<bool>,
    nav: RwSignal<Vec<NavItem>>,
    outbox: RwSignal<Vec<Out>>,
    uploads: RwSignal<Vec<Up>>,
    tray: RwSignal<Vec<u32>>,
    files: StoredValue<HashMap<u32, web_sys::File>, LocalStorage>,
    seq: StoredValue<u32>,
    list: NodeRef<leptos::html::Div>,
    at_bottom: StoredValue<bool>,
    file_count: RwSignal<i64>,
    files_version: RwSignal<u32>,
    draft_tick: RwSignal<u32>,
    // === e2ee ===
    notices: RwSignal<Vec<Notice>>,
    timer: RwSignal<i64>,
    privacy: RwSignal<bool>,
}

/// Opens an encrypted thread with the keys in this browser.
fn reveal_thread(t: &mut Thread) {
    eu::reveal(&mut t.parent);
    eu::reveal_all(&mut t.replies);
}

/// The chat's main list as the server has it now (from its oldest message on): drops messages that are gone from
/// the on-device search index.
fn prune_index(cid: &str, list: &[Msg]) {
    let ids: Vec<&str> = list.iter().map(|m| m.id.as_str()).collect();
    crate::e2ee::index_window(cid, list.first().map(|m| m.created_at.as_str()).unwrap_or(""), &ids);
}

/// A row in the conversation: a message (compact, new day, unread divider, seen) or a notice.
#[derive(Clone)]
enum Item { M(Msg, bool, bool, bool, bool), N(Notice) }

impl S {
    fn next(&self) -> u32 { self.seq.update_value(|s| *s += 1); self.seq.get_value() }
    fn to_bottom(&self) {
        let list = self.list;
        request_animation_frame(move || if let Some(el) = list.get_untracked() { el.set_scroll_top(el.scroll_height()) });
    }
    /// A message came back from the server (send, edit, delete, react): update it wherever it is shown.
    fn put(&self, m: Msg) {
        let mut m = m;
        eu::reveal(&mut m);
        if m.parent_id.is_none() {
            self.messages.update(|list| match list.iter_mut().find(|x| x.id == m.id) {
                Some(x) => *x = m.clone(),
                None => { list.push(m.clone()); list.sort_by(|a, b| a.created_at.cmp(&b.created_at)); }
            });
        }
        self.thread.update(|t| if let Some(t) = t {
            if t.parent.id == m.id { t.parent = m.clone(); }
            if let Some(r) = t.replies.iter_mut().find(|r| r.id == m.id) { *r = m.clone(); }
            else if m.parent_id.as_deref() == Some(t.parent.id.as_str()) {
                t.replies.push(m.clone());
                let n = t.replies.len() as i64;
                t.parent.replies = n;
                let pid = t.parent.id.clone();
                self.messages.update(|l| if let Some(p) = l.iter_mut().find(|x| x.id == pid) { p.replies = n; });
            }
        });
        if !m.attachments.is_empty() || m.deleted_at.is_some() { self.files_version.update(|v| *v += 1); }
    }
    fn open_thread(&self, id: String) {
        let s = *self;
        spawn_local(async move {
            if let Ok(mut t) = api::get::<Thread>(&format!("/api/chat/threads/{id}")).await { reveal_thread(&mut t); s.panel.try_set(false); s.privacy.try_set(false); s.thread.try_set(Some(t)); }
        });
    }
    fn open_image(&self) -> Callback<(Att, Vec<Att>)> {
        let lb = self.lightbox;
        Callback::new(move |(a, all): (Att, Vec<Att>)| { let i = all.iter().position(|x| x.id == a.id).unwrap_or(0); lb.set(Some((all, i))); })
    }
    fn add_files(&self, list: Vec<web_sys::File>) {
        if !can_send() { return; }
        let room = 10usize.saturating_sub(self.tray.with_untracked(|t| t.len()));
        for f in list.into_iter().take(room) {
            let key = self.next();
            self.uploads.update(|u| u.push(Up { key, name: f.name(), size: f.size() as i64, mime: f.type_(), status: UpSt::Uploading }));
            self.tray.update(|t| t.push(key));
            self.files.update_value(|m| { m.insert(key, f); });
            self.upload(key);
        }
    }
    fn upload(&self, key: u32) {
        let s = *self;
        let Some(file) = self.files.with_value(|m| m.get(&key).cloned()) else { return };
        self.uploads.update(|u| if let Some(x) = u.iter_mut().find(|x| x.key == key) { x.status = UpSt::Uploading });
        spawn_local(async move {
            // End-to-end encrypted: the file is encrypted here and only ciphertext is uploaded.
            let r = if crate::e2ee::wait_ready().await { eu::upload(&s.cid.get_value(), &file).await } else { Err("Restore your encryption keys to send files.".to_string()) };
            let st = match r { Ok(a) => UpSt::Done(a), Err(e) => UpSt::Error(e) };
            s.uploads.try_update(|u| if let Some(x) = u.iter_mut().find(|x| x.key == key) { x.status = st });
            s.flush();
        });
    }
    fn drop_upload(&self, key: u32) {
        self.uploads.update(|u| u.retain(|x| x.key != key));
        self.tray.update(|t| t.retain(|x| *x != key));
        self.files.update_value(|m| { m.remove(&key); });
    }
    /// Queue a message; it goes out once its uploads are done (the Next outbox).
    fn submit(&self, body: String, card: Option<Card>) {
        let keys = self.tray.get_untracked();
        self.tray.set(vec![]);
        let temp = self.next();
        self.outbox.update(|o| o.push(Out { temp, body, keys, card, status: "waiting", error: String::new() }));
        self.at_bottom.set_value(true);
        self.to_bottom();
        self.flush();
    }
    fn flush(&self) {
        let s = *self;
        let Some(waiting) = s.outbox.try_with_untracked(|o| o.iter().filter(|x| x.status == "waiting").cloned().collect::<Vec<_>>()) else { return };
        for o in waiting {
            let ups: Vec<Up> = s.uploads.with_untracked(|u| u.iter().filter(|x| o.keys.contains(&x.key)).cloned().collect());
            if ups.iter().any(|u| u.status != UpSt::Uploading && !matches!(u.status, UpSt::Done(_))) || ups.iter().any(|u| u.status == UpSt::Uploading) { continue; }
            let atts: Vec<Att> = ups.iter().filter_map(|u| if let UpSt::Done(a) = &u.status { Some(a.clone()) } else { None }).collect();
            let ids: Vec<String> = atts.iter().map(|a| a.id.clone()).collect();
            s.outbox.update(|ob| if let Some(x) = ob.iter_mut().find(|x| x.temp == o.temp) { x.status = "sending" });
            spawn_local(async move {
                // The text and the files' names and keys are encrypted here (Megolm); the server gets ciphertext.
                let sealed = eu::sealed(&s.cid.get_value(), &o.body, &atts, &s.users.get_value()).await;
                let mut body = match sealed {
                    Ok(b) => b,
                    Err(e) => { s.outbox.try_update(|ob| if let Some(x) = ob.iter_mut().find(|x| x.temp == o.temp) { x.status = "error"; x.error = e; }); return; }
                };
                body["attachmentIds"] = json!(ids);
                if let Some(c) = &o.card { body["ref"] = json!({ "kind": c.kind, "id": c.id }); }
                match api::post::<Msg, _>(&format!("/api/chat/channels/{}/messages", s.cid.get_value()), &body).await {
                    Ok(m) => {
                        if s.outbox.try_update(|ob| ob.retain(|x| x.temp != o.temp)).is_none() { return; }
                        for k in &o.keys { s.drop_upload(*k); }
                        s.put(m);
                        s.to_bottom();
                    }
                    Err(e) => {
                        let msg = if e.status == 0 || e.error.is_empty() { "The message didn’t send. Check your connection and try again.".to_string() } else { e.error };
                        s.outbox.try_update(|ob| if let Some(x) = ob.iter_mut().find(|x| x.temp == o.temp) { x.status = "error"; x.error = msg; });
                    }
                }
            });
        }
    }
}

thread_local! {
    /// Messages deleted with Undo still possible: sent to the server when the window ends, whichever chat is open.
    static PENDING_DELETES: std::cell::RefCell<std::collections::HashSet<String>> = Default::default();
}

/// The person reading is a client: the "shared with a client" warnings are written for staff.
fn viewer_is_client() -> bool {
    use_context::<RwSignal<Option<crate::Me>>>().and_then(|m| m.try_get_untracked().flatten()).is_some_and(|m| m.role == "CLIENT")
}

fn header_sub(ch: &ChannelInfo, members: usize, files: i64, with_counts: bool) -> String {
    let mut counts: Vec<String> = vec![];
    if !ch.is_direct { counts.push(plural(members as i64, "member", "members")); }
    counts.push(plural(files, "file", "files"));
    if ch.shared.is_some() && viewer_is_client() {
        return if with_counts { std::iter::once("Shared with the team".to_string()).chain(counts).collect::<Vec<_>>().join(" · ") } else { "Shared with the team".into() };
    }
    if let Some(sh) = &ch.shared {
        if with_counts { return std::iter::once(format!("Shared with {}", sh.org_name)).chain(counts).collect::<Vec<_>>().join(" · "); }
        let who = match sh.client_names.split_first() {
            Some((first, rest)) => format!(" · {first}{} from {}", if rest.is_empty() { String::new() } else { format!(" and {} other{}", rest.len(), if rest.len() == 1 { "" } else { "s" }) }, sh.org_name),
            None => String::new(),
        };
        return format!("Shared with {}{who}", sh.org_name);
    }
    let topic = ch.topic.clone().filter(|t| !t.is_empty());
    if let (Some(t), false) = (&topic, with_counts) { return t.clone(); }
    topic.into_iter().chain(counts).collect::<Vec<_>>().join(" · ")
}

fn preview_of(m: &Msg) -> Preview {
    Preview {
        id: Some(m.id.clone()),
        author: m.author.name.clone(),
        author_id: m.author.id.clone(),
        body: if m.body.is_empty() && m.ref_kind.is_some() { match m.ref_kind.as_deref() { Some("TASK") => "Shared a task".into(), Some("INVOICE") => "Shared an invoice".into(), _ => "Shared a contract".into() } } else { m.body.clone() },
        at: m.created_at.clone(),
        attachment: m.attachments.first().map(|a| PrevAtt { kind: a.kind.clone(), name: Some(a.name.clone()) }),
        e2ee: None,
    }
}

/// Sending needs this browser's encryption keys: otherwise the passphrase dialog opens.
fn can_send() -> bool {
    match crate::e2ee::status() {
        crate::e2ee::Status::Ready | crate::e2ee::Status::Loading => true,
        _ => { eu::gate().set(true); false }
    }
}

// ───────────── The messenger ─────────────

#[component]
fn Chat(p: Page) -> impl IntoView {
    let t = toasts();
    let first_unread = p.last_read_at.as_ref().and_then(|lr| p.messages.iter().find(|m| m.author.id != p.me.id && ui::ms(&m.created_at) > ui::ms(lr)).map(|m| m.id.clone()));
    let first_unread = StoredValue::new(first_unread);
    let s = S {
        cid: StoredValue::new(p.channel.id.clone()),
        me: StoredValue::new(p.me.clone()),
        users: StoredValue::new(p.users.clone()),
        messages: RwSignal::new({ let mut l = p.messages.clone(); eu::reveal_all(&mut l); prune_index(&p.channel.id, &l); l }),
        thread: RwSignal::new(None),
        cards: RwSignal::new(HashMap::new()),
        hidden_ids: RwSignal::new(HashSet::new()),
        lightbox: RwSignal::new(None),
        panel: RwSignal::new(false),
        nav: RwSignal::new({ let mut n = p.nav.clone(); for x in n.iter_mut() { eu::reveal_nav(x); } n }),
        outbox: RwSignal::new(vec![]),
        uploads: RwSignal::new(vec![]),
        tray: RwSignal::new(vec![]),
        files: StoredValue::new_local(HashMap::new()),
        seq: StoredValue::new(0),
        list: NodeRef::new(),
        at_bottom: StoredValue::new(true),
        file_count: RwSignal::new(p.file_count),
        files_version: RwSignal::new(0),
        draft_tick: RwSignal::new(0),
        notices: RwSignal::new(p.notices.clone()),
        timer: RwSignal::new(p.timer_sec),
        privacy: RwSignal::new(false),
    };
    let can_create = p.can_create_channel;
    let cid = p.channel.id.clone();
    let ch = p.channel.clone();
    let manage = p.manage_members;
    let members = RwSignal::new(p.members.clone());
    let online = RwSignal::new(p.online.iter().cloned().collect::<HashSet<String>>());
    let has_more = RwSignal::new(p.has_more);
    let others_read = RwSignal::new(p.others_read_at.clone());
    let typing = RwSignal::new(Vec::<Typing>::new());
    let version = StoredValue::new(p.v);
    let new_below = RwSignal::new(0usize);
    let connected = RwSignal::new(true);
    let search = RwSignal::new(None::<&'static str>);
    let members_open = RwSignal::new(false);
    let new_channel = RwSignal::new(false);
    let deleting = RwSignal::new(None::<NavItem>);
    let filter = RwSignal::new(FILTER.with(|c| c.get()));
    let show_nav = RwSignal::new(false);
    let nav_list = NodeRef::<leptos::html::Div>::new();
    let row_menu = RwSignal::new(None::<String>);
    let new_chat = RwSignal::new(false);
    // Navigation from async work (the router context isn't there once the task runs).
    let navigate = use_navigate();
    let go = StoredValue::new_local(move |path: String| navigate(&path, Default::default()));
    let nav_to_chat = StoredValue::new_local(move || go.with_value(|f| f("/chat".to_string())));

    // Open at the unread divider rather than the bottom.
    request_animation_frame(move || {
        let Some(el) = s.list.get_untracked() else { return };
        let marker = el.query_selector("[data-unread-divider]").ok().flatten().and_then(|m| m.dyn_into::<web_sys::HtmlElement>().ok());
        match marker {
            Some(m) => { el.set_scroll_top(m.offset_top() - el.client_height() / 2); s.at_bottom.set_value(false); }
            None => el.set_scroll_top(el.scroll_height()),
        }
    });

    // Poll the open chat.
    let busy = StoredValue::new(false);
    let poll = move || {
        if hidden() || busy.try_get_value() != Some(false) { return; }
        busy.set_value(true);
        spawn_local(async move {
            let from = s.messages.with_untracked(|m| m.first().map(|x| x.created_at.clone())).unwrap_or_default();
            let th = s.thread.with_untracked(|t| t.as_ref().map(|t| t.parent.id.clone())).unwrap_or_default();
            let url = format!("/api/chat/channels/{}/poll?v={}&from={}&thread={}", s.cid.get_value(), version.get_value(), js_sys::encode_uri_component(&from), th);
            let r = api::get::<Poll>(&url).await;
            if busy.try_set_value(false).is_some() { return; }
            match r {
                Ok(pl) => {
                    connected.set(true);
                    typing.set(pl.typing);
                    if others_read.get_untracked() != pl.others_read_at { others_read.set(pl.others_read_at); }
                    if let Some(n) = pl.notices { if s.notices.with_untracked(|x| x != &n) { s.notices.set(n); } }
                    if let Some(ts) = pl.timer_sec { if s.timer.get_untracked() != ts { s.timer.set(ts); } }
                    if let Some(mut list) = pl.messages {
                        eu::reveal_all(&mut list);
                        prune_index(&s.cid.get_value(), &list);
                        version.set_value(pl.v);
                        let me = s.me.with_value(|m| m.id.clone());
                        let fresh = s.messages.with_untracked(|old| {
                            let ids: HashSet<&str> = old.iter().map(|m| m.id.as_str()).collect();
                            list.iter().filter(|m| !ids.contains(m.id.as_str()) && m.author.id != me).count()
                        });
                        if fresh > 0 && !s.at_bottom.get_value() { new_below.update(|n| *n += fresh); }
                        if s.messages.with_untracked(|old| old != &list) {
                            if let Some(last) = list.iter().rev().find(|m| m.deleted_at.is_none()) {
                                let pv = preview_of(last);
                                let id = s.cid.get_value();
                                s.nav.update(|n| if let Some(x) = n.iter_mut().find(|x| x.id == id) { x.last = Some(pv) });
                            }
                            s.messages.set(list);
                            if s.at_bottom.get_value() { s.to_bottom(); }
                        }
                        if let Some(fc) = pl.file_count { if fc != s.file_count.get_untracked() { s.file_count.set(fc); s.files_version.update(|v| *v += 1); } }
                        if let Some(m) = pl.members { if members.with_untracked(|x| x != &m) { members.set(m); } }
                        if let Some(mut t) = pl.thread {
                            reveal_thread(&mut t);
                            if s.thread.with_untracked(|cur| cur.as_ref().map(|c| c.parent.id == t.parent.id && c != &t).unwrap_or(false)) { s.thread.set(Some(t)); }
                        }
                    }
                }
                Err(e) if e.status == 404 => nav_to_chat.with_value(|f| f()),
                Err(e) if e.status == 0 => connected.set(false),
                Err(_) => {}
            }
        });
    };
    // With the live link up (live.rs) changes arrive at once, so the poll is only a fallback: every 15 s then.
    let ticks = StoredValue::new(0u32);
    let h1 = set_interval_with_handle(move || {
        ticks.update_value(|t| *t += 1);
        if !crate::live::connected() || ticks.get_value() % 5 == 0 { poll(); }
    }, Duration::from_millis(3000)).ok();

    // Poll the chat list (unread counts, previews, presence, new chats); a mention elsewhere shows a toast.
    let me_name = p.me.name.clone();
    let nav_busy = StoredValue::new(false);
    let poll_nav = move || {
        if hidden() || nav_busy.try_get_value() != Some(false) { return; }
        nav_busy.set_value(true);
        let me_name = me_name.clone();
        spawn_local(async move {
            let r = api::get::<NavPoll>(&format!("/api/chat/nav?open={}", s.cid.get_value())).await;
            if nav_busy.try_set_value(false).is_some() { return; }
            let Ok(mut np) = r else { return };
            for x in np.nav.iter_mut() { eu::reveal_nav(x); }
            let cur = s.cid.get_value();
            if !np.nav.iter().any(|n| n.id == cur) { nav_to_chat.with_value(|f| f()); return; }
            let old = s.nav.get_untracked();
            for n in &np.nav {
                if n.id == cur { continue; }
                let Some(last) = &n.last else { continue };
                let before = old.iter().find(|o| o.id == n.id).and_then(|o| o.last.as_ref()).and_then(|l| l.id.clone());
                if before.is_some() && before != last.id && last.body.contains(&format!("@{me_name}")) {
                    t.info(format!("{} mentioned you: {}", last.author, last.body));
                }
            }
            // The open chat keeps its preview from the messages on screen.
            let mut nav = np.nav;
            if let Some(x) = nav.iter_mut().find(|x| x.id == cur) { x.unread = 0; }
            if nav != old { s.nav.set(nav); }
            let on: HashSet<String> = np.online.into_iter().collect();
            if online.with_untracked(|o| o != &on) { online.set(on); }
        });
    };
    let nav_ticks = StoredValue::new(0u32);
    let poll_nav_live = poll_nav.clone();
    let poll_nav_first = poll_nav.clone();
    let h2 = set_interval_with_handle(move || {
        nav_ticks.update_value(|t| *t += 1);
        if !crate::live::connected() || nav_ticks.get_value() % 3 == 0 { poll_nav(); }
    }, Duration::from_millis(10000)).ok();

    // Live (the Socket.IO events of ChatView): this chat reloads at once when a message, edit, reaction or member
    // change lands, when someone types (and again when "typing" runs out) and when the others read it ("Seen");
    // the chat list on activity in any chat and when someone comes online. A follow-up poll catches a change that
    // landed while a poll was already on its way.
    crate::live::join(format!("channel:{}", p.channel.id));
    crate::live::on(move |name, d| {
        let here = s.cid.try_get_value().is_some_and(|c| d["channelId"].as_str() == Some(c.as_str()));
        match name {
            "channel:changed" | "channel:read" if here => { poll(); set_timeout(poll, Duration::from_millis(700)); }
            "typing" if here => { poll(); set_timeout(poll, Duration::from_millis(3700)); }
            "channel:activity" | "presence" => poll_nav_live(),
            // === e2ee === delivery and read ticks on my encrypted messages
            "e2ee:receipt" if here => {
                let (mid, st) = (d["messageId"].as_str().unwrap_or_default().to_string(), d["receipt"].as_str().map(String::from));
                s.messages.update(|l| if let Some(m) = l.iter_mut().find(|m| m.id == mid) { m.receipt = st.clone(); });
                s.thread.update(|t| if let Some(t) = t { for m in std::iter::once(&mut t.parent).chain(t.replies.iter_mut()) { if m.id == mid { m.receipt = st.clone(); } } });
            }
            "connect" => { poll(); poll_nav_live(); }
            _ => {}
        }
    });
    on_cleanup(move || { if let Some(h) = h1 { h.clear() } if let Some(h) = h2 { h.clear() } });
    // Opened from what this tab kept: catch up at once. Then load the next few chats in the list ahead of a click.
    poll();
    set_timeout(move || { if nav_busy.try_get_value().is_some() { poll_nav_first(); } }, Duration::from_millis(150));
    set_timeout(move || {
        let ids: Vec<String> = s.nav.try_with_untracked(|n| n.iter().take(8).map(|x| x.id.clone()).collect()).unwrap_or_default();
        for id in ids { preload(id); }
    }, Duration::from_millis(1200));
    request_animation_frame(move || if let Some(el) = nav_list.get_untracked() { el.set_scroll_top(NAV_SCROLL.with(|c| c.get())); });
    on_cleanup(move || {
        if let Some(el) = nav_list.get_untracked() { NAV_SCROLL.with(|c| c.set(el.scroll_top())); }
        if let Some(f) = filter.try_get_untracked() { FILTER.with(|c| c.set(f)); }
        // Keep the chat as it was left, read up to its last message, for the next time it is opened.
        let (Some(cid), Some(list)) = (s.cid.try_get_value(), s.messages.try_get_untracked()) else { return };
        // The chat list is the same in every chat: the newest copy goes to all of them.
        if let Some(n) = s.nav.try_get_untracked() { PAGES.with(|m| for p in m.borrow_mut().values_mut() { p.nav = n.clone(); }); }
        PAGES.with(|m| if let Some(p) = m.borrow_mut().get_mut(&cid) {
            p.last_read_at = list.last().map(|x| x.created_at.clone()).or(p.last_read_at.take());
            p.messages = list;
            if let Some(v) = version.try_get_value() { p.v = v; }
            if let Some(x) = members.try_get_untracked() { p.members = x; }
            if let Some(x) = has_more.try_get_untracked() { p.has_more = x; }
            if let Some(x) = others_read.try_get_untracked() { p.others_read_at = x; }
            if let Some(x) = s.notices.try_get_untracked() { p.notices = x; }
            if let Some(x) = s.file_count.try_get_untracked() { p.file_count = x; }
        });
    });

    // Shared cards: resolve the ones not seen yet (as this viewer may see them).
    let asked = StoredValue::new(HashSet::<String>::new());
    Effect::new(move |_| {
        let mut want: Vec<String> = s.messages.with(|l| l.iter().filter(|m| m.ref_kind.is_some() && m.deleted_at.is_none()).map(|m| m.id.clone()).collect());
        if let Some(t) = s.thread.get() { for m in std::iter::once(&t.parent).chain(t.replies.iter()) { if m.ref_kind.is_some() { want.push(m.id.clone()); } } }
        want.retain(|id| !asked.with_value(|a| a.contains(id)));
        if want.is_empty() { return; }
        asked.update_value(|a| a.extend(want.iter().cloned()));
        spawn_local(async move {
            if let Ok(map) = api::post::<HashMap<String, Option<Card>>, _>(&format!("/api/chat/channels/{}/refs", s.cid.get_value()), &json!({ "ids": want })).await {
                s.cards.try_update(|c| for id in &want { c.insert(id.clone(), map.get(id).cloned().flatten()); });
            }
        });
    });

    // === e2ee === keys arrived (or were restored): open the messages that were waiting, and the chat list.
    Effect::new(move |_| {
        eu::keys().get();
        if s.messages.with_untracked(|l| l.iter().any(|m| m.lock == eu::WAITING)) { s.messages.update(|l| { eu::reopen(l); }); }
        if s.thread.with_untracked(|t| t.as_ref().is_some_and(|t| std::iter::once(&t.parent).chain(t.replies.iter()).any(|m| m.lock == eu::WAITING))) {
            s.thread.update(|t| if let Some(t) = t { eu::reopen(std::slice::from_mut(&mut t.parent)); eu::reopen(&mut t.replies); });
        }
        if s.nav.with_untracked(|n| n.iter().any(|x| x.last.as_ref().is_some_and(|l| l.e2ee.is_some()))) { s.nav.update(|n| for x in n.iter_mut() { eu::reveal_nav(x); }); }
    });
    // Read receipts: encrypted messages from others that are on screen (once each).
    Effect::new(move |_| {
        let me = s.me.with_value(|m| m.id.clone());
        let ids: Vec<String> = s.messages.with(|l| l.iter().filter(|m| m.author.id != me && m.e2ee.is_some() && m.lock == eu::OPENED && m.deleted_at.is_none()).map(|m| m.id.clone()).collect());
        if !ids.is_empty() && !hidden() { eu::ack(&s.cid.get_value(), vec![], ids); }
    });

    let older = move |_| {
        let Some(first) = s.messages.with_untracked(|m| m.first().map(|x| x.created_at.clone())) else { return };
        let h = s.list.get_untracked().map(|el| el.scroll_height()).unwrap_or(0);
        spawn_local(async move {
            if let Ok(mut more) = api::get::<Vec<Msg>>(&format!("/api/chat/channels/{}/older?before={}", s.cid.get_value(), js_sys::encode_uri_component(&first))).await {
                eu::reveal_all(&mut more);
                has_more.try_set(more.len() >= 50);
                s.messages.try_update(|l| { let mut m = more; m.extend(l.drain(..)); *l = m; });
                request_animation_frame(move || if let Some(el) = s.list.get_untracked() { el.set_scroll_top(el.scroll_height() - h) });
            }
        });
    };

    let pin = move |id: String, was: bool| {
        s.nav.update(|n| if let Some(x) = n.iter_mut().find(|x| x.id == id) { x.pinned = !was });
        spawn_local(async move {
            match api::post::<Value, _>(&format!("/api/chat/channels/{id}/pin"), &json!({ "pinned": !was })).await {
                Ok(v) => { let p = v["pinned"].as_bool().unwrap_or(!was); s.nav.try_update(|n| if let Some(x) = n.iter_mut().find(|x| x.id == id) { x.pinned = p }); }
                Err(e) => { s.nav.try_update(|n| if let Some(x) = n.iter_mut().find(|x| x.id == id) { x.pinned = was }); t.error(if e.error.is_empty() { "Couldn’t pin this chat.".into() } else { e.error }); }
            }
        });
    };
    let mark_read = move |id: String| {
        s.nav.update(|n| if let Some(x) = n.iter_mut().find(|x| x.id == id) { x.unread = 0 });
        spawn_local(async move { let _ = api::post::<Value, _>(&format!("/api/chat/channels/{id}/read"), &json!({})).await; });
    };

    let typing_line = move || typing.with(|tp| {
        if tp.is_empty() { return None; }
        let names: Vec<String> = tp.iter().map(|x| crate::first_name(&x.name)).collect();
        Some(format!("{} {} typing…", names.join(", "), if names.len() > 1 { "are" } else { "is" }))
    });
    let me_id = p.me.id.clone();
    let unread_total = {
        let cid = cid.clone();
        move || s.nav.with(|n| n.iter().filter(|x| x.id != cid && x.unread > 0).count())
    };

    // ── Chat list ──
    let chat_list = {
        let cid = cid.clone();
        let me_id = me_id.clone();
        move || {
            s.draft_tick.get();
            let nav = s.nav.get();
            let f = filter.get();
            let shown: Vec<NavItem> = nav.iter().filter(|n| match f { "unread" => n.id != cid && n.unread > 0, "channels" => !n.is_direct, "direct" => n.is_direct, _ => true }).cloned().collect();
            let at = |n: &NavItem| n.last.as_ref().map(|l| ui::ms(&l.at)).unwrap_or(0.0);
            let is_pinned = |n: &NavItem| n.always_pinned || n.pinned;
            let mut pinned: Vec<NavItem> = shown.iter().filter(|n| is_pinned(n)).cloned().collect();
            pinned.sort_by(|a, b| if a.always_pinned { std::cmp::Ordering::Less } else if b.always_pinned { std::cmp::Ordering::Greater } else { at(b).partial_cmp(&at(a)).unwrap_or(std::cmp::Ordering::Equal) });
            let mut rest: Vec<NavItem> = shown.iter().filter(|n| !is_pinned(n)).cloned().collect();
            rest.sort_by(|a, b| at(b).partial_cmp(&at(a)).unwrap_or(std::cmp::Ordering::Equal));
            let row = |n: NavItem, pinned_row: bool| {
                let active = n.id == cid;
                let unread_shown = n.unread > 0 && !active;
                let draft = !active && !draft_get(&format!("fd:draft:{}:", n.id)).trim().is_empty();
                let who = n.last.as_ref().and_then(|l| if l.author_id == me_id { Some("You".to_string()) } else if n.is_direct { None } else { Some(crate::first_name(&l.author)) });
                let is_on = n.other_user_id.as_ref().map(|o| online.with_untracked(|s| s.contains(o)));
                let on_sig: Signal<Option<bool>> = { let oid = n.other_user_id.clone(); Signal::derive(move || oid.as_ref().and_then(|o| online.with(|s| s.contains(o).then_some(true)))) };
                let _ = is_on;
                let text = match &n.last {
                    Some(l) => if !l.body.is_empty() { l.body.clone() } else { match l.attachment.as_ref().map(|a| a.kind.as_str()) { Some("IMAGE") => "Photo".into(), Some("AUDIO") => "Voice message".into(), _ => l.attachment.as_ref().and_then(|a| a.name.clone()).unwrap_or_default() } },
                    None => if n.is_direct { "Start a conversation".into() } else { "No messages yet".into() },
                };
                let att_icon = n.last.as_ref().filter(|l| l.body.is_empty()).and_then(|l| l.attachment.as_ref()).map(|a| if a.kind == "IMAGE" { ci::IMAGE_FILL } else { ci::PAPERCLIP_FILL });
                let (id1, id2, id3, id4) = (n.id.clone(), n.id.clone(), n.id.clone(), n.id.clone());
                let (id5, id6) = (n.id.clone(), n.id.clone());
                let n2 = n.clone();
                let can_pin = !n.always_pinned;
                let menu_open = move || row_menu.get().as_deref() == Some(id1.as_str());
                let menu_open2 = menu_open.clone();
                let name = n.name.clone();
                let more_label = format!("More options for {}", n.name);
                view! {
                    <div class="group relative" on:pointerenter=move |_| preload(id5.clone()) on:touchstart=move |_| preload(id6.clone())>
                        <A href=format!("/chat/{}", n.id) attr:aria-current=active.then_some("page") on:click=move |_| show_nav.set(false)
                            attr:class=if active { "flex items-center gap-2.5 px-2.5 py-2 rounded-lg border bg-brand-subtle border-selected" } else { "flex items-center gap-2.5 px-2.5 py-2 rounded-lg border border-transparent hover:bg-surface-2" }>
                            {if n.is_direct { view! { <Av name=n.name.clone() size=36 online=on_sig photo=n.photo.clone() /> }.into_any() } else { channel_avatar(n.is_private, 36).into_any() }}
                            <span class="flex-1 min-w-0 flex flex-col gap-0.5">
                                <span class="flex items-center gap-1.5 min-w-0">
                                    <span class=if unread_shown { "text-sm leading-[1.5] truncate font-semibold text-fg" } else { "text-sm leading-[1.5] truncate font-medium text-fg" }>{n.name.clone()}</span>
                                    {(n.external && !viewer_is_client()).then(|| view! { <span class="tag-warning font-medium leading-[1.3] shrink-0" title="Shared with a client">"External"</span> })}
                                    <span class="flex-1"></span>
                                    {draft.then(|| view! { <span aria-label="Unsent draft" class="contents"><Svg html=ic(ci::L_PENCIL, "size-3 text-faint shrink-0") /></span> })}
                                    {pinned_row.then(|| view! { <span aria-label=if n.always_pinned { "Always pinned" } else { "Pinned" } class="contents"><Svg html=ic(ci::PIN_FILL, "size-3.5 text-subtle shrink-0") /></span> })}
                                    {n.last.as_ref().map(|l| view! { <span class=if unread_shown { "text-xs leading-[1.5] tabular-nums shrink-0 group-hover:invisible group-focus-within:invisible text-brand-text" } else { "text-xs leading-[1.5] tabular-nums shrink-0 group-hover:invisible group-focus-within:invisible text-faint" }>{preview_time(&l.at)}</span> })}
                                </span>
                                <span class="flex items-center gap-2 min-w-0">
                                    <span class="flex-1 min-w-0 text-sm leading-[1.5] text-muted truncate flex items-center gap-1">
                                        {who.map(|w| view! { <span class="text-fg shrink-0">{format!("{w}:")}</span> })}
                                        {att_icon.map(|i| view! { <Svg html=ic(i, "size-3.5 shrink-0 text-subtle") /> })}
                                        <span class="truncate">{text}</span>
                                    </span>
                                    {unread_shown.then(|| view! { <span class="min-w-5 h-5 px-1.5 rounded-full bg-brand text-white text-xs font-medium leading-5 text-center tabular-nums shrink-0">{n.unread}</span> })}
                                </span>
                            </span>
                        </A>
                        <div class=move || if menu_open() { "absolute right-2 top-2 gap-0.5 bg-surface-2 border border-hover rounded-lg p-1 flex" } else { "absolute right-2 top-2 gap-0.5 bg-surface-2 border border-hover rounded-lg p-1 hidden group-hover:flex group-focus-within:flex" }>
                            {if can_pin { let id = id2.clone(); view! {
                                <button class="p-1.5 rounded hover:bg-surface text-subtle hover:text-fg" title=if pinned_row { "Unpin" } else { "Pin to top" } aria-label=format!("{} {}", if pinned_row { "Unpin" } else { "Pin" }, name) aria-pressed=pinned_row.to_string()
                                    on:click=move |_| pin(id.clone(), pinned_row)><Svg html=ic(ci::PIN_FILL, "size-3.5") /></button>
                            }.into_any() } else { view! { <span class="p-1.5 text-faint" title="#announcements is always pinned"><Svg html=ic(ci::PIN_FILL, "size-3.5") /></span> }.into_any() }}
                            <button class="p-1.5 rounded hover:bg-surface text-subtle hover:text-fg" title="More" aria-label=more_label aria-haspopup="menu"
                                on:click=move |_| row_menu.update(|m| *m = if m.as_deref() == Some(id3.as_str()) { None } else { Some(id3.clone()) })><Svg html=ic(ci::ELLIPSIS_FILL, "size-3.5") /></button>
                        </div>
                        <Show when=menu_open2>
                            {let (id, n3) = (id4.clone(), n2.clone()); view! {
                            <div class="fixed inset-0 z-30" on:click=move |_| row_menu.set(None)></div>
                            <div role="menu" aria-label=n3.name.clone() class="absolute right-2 top-11 z-40 w-48 rounded-xl border border-line-strong bg-surface-2 p-1 shadow-[0_12px_32px_-4px_rgba(0,0,0,0.45)]">
                                {if can_pin { let id = id.clone(); view! { <button role="menuitem" class="w-full flex items-center gap-2 px-2.5 h-9 rounded text-sm hover:bg-surface" on:click=move |_| { row_menu.set(None); pin(id.clone(), pinned_row); }>
                                    <Svg html=ic(ci::PIN_FILL, "size-3.5 text-subtle") />{if pinned_row { "Unpin" } else { "Pin to top" }}</button> }.into_any() }
                                 else { view! { <p class="px-2.5 py-2 text-xs leading-[1.5] text-faint">"#announcements is always pinned"</p> }.into_any() }}
                                {let id = id.clone(); view! { <button role="menuitem" disabled=!unread_shown class="w-full flex items-center gap-2 px-2.5 h-9 rounded text-sm enabled:hover:bg-surface disabled:text-faint" on:click=move |_| { row_menu.set(None); mark_read(id.clone()); }>
                                    <Svg html=ic(ci::READ_TICKS, "w-3.5 text-subtle") />"Mark as read"</button> }}
                                {n3.can_delete.then(|| { let n4 = n3.clone(); view! { <button role="menuitem" class="w-full flex items-center gap-2 px-2.5 h-9 rounded text-sm text-delayed hover:bg-surface" on:click=move |_| { row_menu.set(None); deleting.set(Some(n4.clone())); }>
                                    <Svg html=ic(ci::TRASH_FILL, "size-3.5") />"Delete channel"</button> } })}
                            </div>
                            }}
                        </Show>
                    </div>
                }
            };
            let (np, nr, ns) = (pinned.len(), rest.len(), shown.len());
            view! {
                {(np > 0).then(|| view! { <p class="px-2.5 pt-3 pb-1 text-xs font-medium leading-[1.3] text-faint">"Pinned"</p> })}
                {pinned.into_iter().map(|n| row(n, true)).collect_view()}
                {(np > 0 && nr > 0).then(|| view! { <p class="px-2.5 pt-3 pb-1 text-xs font-medium leading-[1.3] text-faint">"All chats"</p> })}
                {rest.into_iter().map(|n| row(n, false)).collect_view()}
                {(ns == 0).then(|| view! { <p class="px-2.5 py-6 text-xs leading-[1.5] text-faint text-center">{if f == "unread" { "You’re all caught up." } else { "No chats here yet." }}</p> })}
            }
        }
    };

    // New chat: new channel and the people you can start a direct message with.
    let dm_candidates = move || {
        let dm: HashSet<String> = s.nav.with(|n| n.iter().filter(|x| x.is_direct).filter_map(|x| x.other_user_id.clone()).collect());
        let me = s.me.with_value(|m| m.id.clone());
        s.users.with_value(|u| u.iter().filter(|x| x.id != me && (!x.is_client || x.can_dm) && !dm.contains(&x.id)).cloned().collect::<Vec<_>>())
    };
    let open_direct = move |uid: String| {
        new_chat.set(false);
        spawn_local(async move {
            match api::post::<Value, _>("/api/chat/direct", &json!({ "userId": uid })).await {
                Ok(v) => go.with_value(|f| f(format!("/chat/{}", v["id"].as_str().unwrap_or_default()))),
                Err(e) => t.error(e.error),
            }
        });
    };

    // ── Messages ──
    let me_for_rows = p.me.id.clone();
    let rows = move || {
        let hide = s.hidden_ids.get();
        let seen_at = others_read.get().map(|x| ui::ms(&x));
        let fu = first_unread.get_value();
        let list: Vec<Msg> = s.messages.get().into_iter().filter(|m| !hide.contains(&m.id)).collect();
        // Notices (keys changed, disappearing messages) between the messages, by time; none before the loaded ones.
        let oldest = if has_more.get() { list.first().map(|m| ui::ms(&m.created_at)).unwrap_or(0.0) } else { 0.0 };
        let mut notices: std::collections::VecDeque<Notice> = s.notices.get().into_iter().filter(|n| ui::ms(&n.created_at) >= oldest).collect();
        let mut out: Vec<(String, Item)> = vec![];
        for (i, m) in list.iter().enumerate() {
            while notices.front().is_some_and(|n| ui::ms(&n.created_at) <= ui::ms(&m.created_at)) {
                let n = notices.pop_front().unwrap_or_else(|| unreachable!());
                out.push((format!("n{}", n.id), Item::N(n)));
            }
            let prev = if i > 0 { list.get(i - 1) } else { None };
            let new_day = prev.map(|p| !same_day(&p.created_at, &m.created_at)).unwrap_or(true);
            let divider = fu.as_deref() == Some(m.id.as_str());
            let compact = !new_day && !divider && prev.map(|p| p.author.id == m.author.id && ui::ms(&m.created_at) - ui::ms(&p.created_at) < 300_000.0).unwrap_or(false);
            let seen = m.author.id == me_for_rows && seen_at.map(|s| ui::ms(&m.created_at) <= s).unwrap_or(false);
            let key = format!("{}|{compact}|{new_day}|{divider}|{seen}", m.sig());
            out.push((key, Item::M(m.clone(), compact, new_day, divider, seen)));
        }
        out.extend(notices.into_iter().map(|n| (format!("n{}", n.id), Item::N(n))));
        out
    };

    let ch_name_label = if ch.is_direct { ch.name.clone() } else { format!("#{}", ch.name) };
    let external = ch.shared.as_ref().filter(|_| !viewer_is_client()).map(|s| s.org_name.clone());
    let placeholder = if ch.is_direct { format!("Message {}", ch.name) } else if ch.shared.is_some() && external.is_none() { "Message the team".to_string() } else if let Some(o) = &external { format!("Message #{} — {o} will see this", ch.name) } else { format!("Message #{}", ch.name) };
    let ch2 = ch.clone();
    let ch3 = ch.clone();
    let ch_label2 = ch_name_label.clone();
    let ch_label3 = ch_name_label.clone();
    let ch_label4 = ch_name_label.clone();
    let cid_for_delete = cid.clone();
    let cid_for_files = cid.clone();
    let cid_for_members = cid.clone();
    let cid_for_search = cid.clone();
    let cid_for_privacy = cid.clone();
    let privacy_other = ch.other_user_id.clone().map(|o| (o, ch.name.clone()));
    let ch_name_plain = ch.name.clone();
    let is_direct = ch.is_direct;
    let dm_name = ch.name.clone();
    let open_image = s.open_image();

    view! {
        <div class="h-full flex max-md:fixed max-md:inset-0 max-md:z-30 max-md:bg-ink" data-no-motion>
            <Show when=move || show_nav.get()><div class="sm:hidden fixed inset-0 z-40 bg-black/60" on:click=move |_| show_nav.set(false)></div></Show>
            <aside aria-label="Chats" class=move || if show_nav.get() { "w-[340px] shrink-0 flex-col bg-surface border-r border-line flex fixed inset-y-0 left-0 z-50 w-[86vw] max-w-[340px] shadow-2xl" } else { "w-[340px] shrink-0 flex-col bg-surface border-r border-line hidden md:flex" }>
                <div class="px-3 pt-3 flex items-center gap-2">
                    <button on:click=move |_| search.set(Some("all")) class="flex-1 min-w-0 h-9 rounded-full bg-surface-2 px-3.5 flex items-center gap-2 text-sm text-faint text-left hover:bg-hover">
                        <Svg html=ic(ci::SEARCH_FILL, "size-4 text-subtle shrink-0") /><span class="truncate">"Search chats and messages"</span>
                    </button>
                    <div class="relative shrink-0">
                        <button type="button" on:click=move |_| new_chat.update(|v| *v = !*v) aria-expanded=move || new_chat.get().to_string() aria-label="New chat" title="New chat"
                            class=move || if new_chat.get() { "size-9 grid place-items-center rounded-lg bg-brand-subtle border border-selected" } else { "size-9 grid place-items-center rounded-lg bg-surface-2 hover:bg-hover" }>
                            <Svg html=ic(ci::PLUS_CIRCLE_FILL, "size-4 text-fg") /></button>
                        <Show when=move || new_chat.get()>
                            <div class="fixed inset-0 z-30" on:click=move |_| new_chat.set(false)></div>
                            <div class="absolute right-0 top-full mt-2 z-40 w-[300px] max-w-[calc(100vw-16px)] rounded-xl border border-line-strong bg-surface-2 p-2 shadow-[0_12px_32px_-4px_rgba(0,0,0,0.45)]">
                                <p class="px-2 pt-1 pb-2 text-base font-semibold leading-[1.4]">"New chat"</p>
                                {can_create.then(|| view! { <div class="px-1 pb-2"><button on:click=move |_| { new_chat.set(false); new_channel.set(true); } class="w-full flex items-center gap-2.5 px-1 h-10 rounded-md text-sm text-fg hover:bg-surface">{channel_avatar(false, 24)}"New channel"</button></div> })}
                                <div class="max-h-72 overflow-y-auto">
                                    {move || { let c = dm_candidates(); let none = c.is_empty(); view! {
                                        {c.into_iter().map(|u| { let id = u.id.clone(); let oid = u.id.clone(); view! {
                                            <button class="w-full flex items-center gap-2.5 px-2 h-10 rounded-md text-sm text-fg hover:bg-surface" on:click=move |_| open_direct(id.clone())>
                                                <Av name=u.name.clone() size=24 online=Signal::derive(move || online.with(|s| s.contains(&oid).then_some(true))) photo=u.photo.clone() /><span class="flex-1 text-left truncate">{u.name.clone()}</span>
                                            </button>
                                        } }).collect_view()}
                                        {none.then(|| view! { <p class="px-2 py-2 text-xs leading-[1.5] text-faint">"You already have a chat with everyone you can message."</p> })}
                                    } }}
                                </div>
                            </div>
                        </Show>
                    </div>
                </div>
                <div class="px-3 pt-3 pb-1 flex gap-1.5 flex-wrap" role="tablist" aria-label="Filter chats">
                    {[("all", "All"), ("unread", "Unread"), ("channels", "Channels"), ("direct", "Direct")].into_iter().map(|(k, label)| { let ut = unread_total.clone(); view! {
                        <button role="tab" aria-selected=move || (filter.get() == k).to_string() on:click=move |_| filter.set(k)
                            class=move || if filter.get() == k { "h-7 px-3 rounded-full text-xs font-medium leading-[1.3] flex items-center gap-1.5 bg-brand-subtle border border-selected text-fg" } else { "h-7 px-3 rounded-full text-xs font-medium leading-[1.3] flex items-center gap-1.5 bg-surface-2 text-muted hover:text-fg" }>
                            {label}{move || (k == "unread" && ut() > 0).then(|| view! { <span class="text-brand-text tabular-nums">{ut()}</span> })}
                        </button>
                    } }).collect_view()}
                </div>
                <div node_ref=nav_list class="flex-1 overflow-y-auto px-3 pb-3">{chat_list}</div>
            </aside>

            <section class="flex-1 flex flex-col min-w-0 bg-ink">
                <header class="min-h-[64px] shrink-0 border-b border-line px-3 sm:px-6 py-3 flex items-center gap-3">
                    <button class="sm:hidden relative btn-ghost btn-sm px-2" on:click=move |_| show_nav.set(true) aria-label="Switch chat">
                        <Svg html=ic(ci::L_MENU, "size-5") />
                        {let ut = unread_total.clone(); move || (ut() > 0).then(|| view! { <span class="absolute top-1 right-1 size-2 rounded-full bg-delayed"></span> })}
                    </button>
                    {if ch.is_direct { let oid = ch.other_user_id.clone(); view! { <Av name=ch.name.clone() size=40 online=Signal::derive(move || oid.as_ref().map(|o| online.with(|s| s.contains(o)))) photo=ch.photo.clone() /> }.into_any() } else { channel_avatar(ch.is_private, 40).into_any() }}
                    <div class="min-w-0 flex-1">
                        <div class="flex items-center gap-2 min-w-0">
                            <h1 class="text-base font-semibold leading-[1.4] truncate">{ch.name.clone()}</h1>
                            {eu::lock_icon("size-3.5 shrink-0 text-subtle")}
                            {move || (s.timer.get() > 0).then(|| view! {
                                <span class="shrink-0 inline-flex items-center gap-1 text-xs leading-[1.3] text-muted tabular-nums" title=format!("Disappearing messages: {}", eu::timer_label(s.timer.get())) data-timer=s.timer.get().to_string()>
                                    <Svg html=ic(ci::CLOCK_FILL, "size-3.5 text-subtle") />{eu::timer_short(s.timer.get())}</span>
                            })}
                            {(ch.shared.is_some() && !viewer_is_client()).then(|| view! { <span class="tag-warning shrink-0 font-medium leading-[1.3]">"External"</span> })}
                        </div>
                        <p class="text-xs leading-[1.5] text-muted truncate">
                            {move || header_sub(&ch2, members.with(|m| m.len()), s.file_count.get(), s.panel.get())}
                            {move || typing_line().map(|l| view! { <span aria-hidden="true">" · "</span><span class="text-brand-text">{l}</span> })}
                        </p>
                    </div>
                    <button type="button" on:click=move |_| search.set(Some("chat")) aria-label="Search in chat" title="Search in chat" class="size-9 shrink-0 grid place-items-center rounded-full text-subtle enabled:hover:bg-surface-2 enabled:hover:text-fg disabled:cursor-default">
                        <Svg html=ic(ci::SEARCH_FILL, "size-[18px]") /></button>
                    <button type="button" on:click=move |_| { s.thread.set(None); s.panel.set(false); s.privacy.update(|p| *p = !*p); } aria-label="Privacy and security" title="Privacy and security" aria-pressed=move || s.privacy.get().to_string()
                        class=move || if s.privacy.get() { "size-9 shrink-0 grid place-items-center rounded-full text-subtle enabled:hover:bg-surface-2 enabled:hover:text-fg bg-brand-subtle text-brand-text" } else { "size-9 shrink-0 grid place-items-center rounded-full text-subtle enabled:hover:bg-surface-2 enabled:hover:text-fg" }>
                        <Svg html=ic(ci::L_SHIELD_CHECK, "size-[18px]") /></button>
                    <button type="button" on:click=move |_| { s.thread.set(None); s.privacy.set(false); s.panel.update(|p| *p = !*p); } aria-label="Files & media" title="Files & media" aria-pressed=move || s.panel.get().to_string()
                        class=move || if s.panel.get() { "size-9 shrink-0 grid place-items-center rounded-full text-subtle enabled:hover:bg-surface-2 enabled:hover:text-fg disabled:cursor-default bg-brand-subtle text-brand-text" } else { "size-9 shrink-0 grid place-items-center rounded-full text-subtle enabled:hover:bg-surface-2 enabled:hover:text-fg disabled:cursor-default" }>
                        <Svg html=ic(ci::FOLDER_FILL, "size-[18px]") /></button>
                    {(!ch.is_direct).then(|| view! {
                        <button type="button" on:click=move |_| members_open.set(true) disabled=!manage aria-label="Members"
                            title=move || members.with(|m| format!("{}: {}", plural(m.len() as i64, "member", "members"), m.iter().map(|x| x.name.clone()).collect::<Vec<_>>().join(", ")))
                            class="size-9 shrink-0 grid place-items-center rounded-full text-subtle enabled:hover:bg-surface-2 enabled:hover:text-fg disabled:cursor-default">
                            <Svg html=ic(ci::USERS_FILL, "size-[18px]") /></button>
                    })}
                </header>
                <Show when=move || members_open.get()>
                    <ChannelMembers channel_id=cid_for_members.clone() channel_name=ch_name_plain.clone() close=Callback::new(move |_| members_open.set(false)) />
                </Show>
                <Show when=move || !connected.get()>
                    <div class="px-6 max-md:px-4 pt-3 w-full max-w-[808px] mx-auto">
                        {recovery("info", ci::L_TIMER, "You’re offline".into(), Some("Your timer keeps running. Messages you send wait here and go out when you’re back.".into()), None)}
                    </div>
                </Show>

                <div class="relative flex-1 min-h-0 flex flex-col">
                    <div node_ref=s.list class="flex-1 overflow-y-auto px-4 sm:px-6 py-4" role="log" aria-live="polite" aria-label=format!("Messages in {}", ch.name)
                        on:scroll=move |_| if let Some(el) = s.list.get_untracked() {
                            let b = el.scroll_height() - el.scroll_top() - el.client_height() < 80;
                            s.at_bottom.set_value(b);
                            if b && new_below.get_untracked() > 0 { new_below.set(0); }
                        }>
                        <div class="min-h-full w-full max-w-[760px] mx-auto flex flex-col justify-end gap-1">
                            <Show when=move || has_more.get()><div class="text-center mb-4"><button class="btn-ghost btn-sm" on:click=older>"Load earlier messages"</button></div></Show>
                            {move || s.messages.with(|m| m.is_empty()).then(|| if is_direct { view! {
                                <div class="text-center text-muted py-16">
                                    <p class="text-base leading-[1.4] font-semibold text-fg">{format!("This is the start of your conversation with {dm_name}")}</p>
                                    <p class="text-xs leading-[1.5]">"Say hello 👋"</p>
                                </div>
                            }.into_any() } else { view! {
                                <div class="py-12 flex flex-col items-center gap-2.5 text-center">
                                    <span class="size-14 rounded-full bg-brand-subtle grid place-items-center"><Svg html=ic(ci::MESSAGE_SQUARE_FILL, "size-6 text-brand-text") /></span>
                                    <h3 class="text-base leading-[1.4] font-semibold text-fg">"Say hello to your team"</h3>
                                    {can_create.then(|| view! {
                                        <p class="text-xs leading-[1.5] text-muted max-w-[420px]">"Create a channel for a project, or use Slack instead."</p>
                                        <div class="flex flex-wrap justify-center gap-2">
                                            <button on:click=move |_| new_channel.set(true) class=EMPTY_PRIMARY>"Create channel"</button>
                                            <A href="/settings/modules" attr:class=EMPTY_GHOST>"Connect Slack"</A>
                                        </div>
                                    })}
                                </div>
                            }.into_any() })}
                            <For each=rows key=|r| r.0.clone() let:r>
                                {match r.1 {
                                    Item::N(n) => eu::notice_row(&n, &s.me.with_value(|m| m.id.clone())).into_any(),
                                    Item::M(m, compact, new_day, divider, seen) => { let id = m.id.clone(); let created = m.created_at.clone(); view! {
                                        {new_day.then(|| pill(day_label(&created), false))}
                                        {divider.then(|| pill("Unread messages".into(), true))}
                                        <MessageRow s=s m=m compact=compact seen=seen narrow=false on_thread=Some(Callback::new(move |_| s.open_thread(id.clone()))) />
                                    }.into_any() }
                                }}
                            </For>
                            <For each=move || s.outbox.get() key=move |o| format!("{}{}{:?}", o.temp, o.status, s.uploads.with_untracked(|u| u.iter().filter(|x| o.keys.contains(&x.key)).map(|x| format!("{:?}", matches!(x.status, UpSt::Done(_)))).collect::<Vec<_>>())) let:o>
                                {outgoing(s, o, connected)}
                            </For>
                            {move || typing.with(|tp| tp.first().cloned()).map(|ty| view! {
                                <div class="flex items-end gap-3 pt-2" aria-label=typing_line()>
                                    <Av name=ty.name.clone() size=32 photo=ty.photo.clone() />
                                    <div class="h-9 px-3.5 rounded-xl rounded-tl-[4px] bg-surface-2 flex items-center gap-1" aria-hidden="true">
                                        <span class="size-1.5 rounded-full bg-muted"></span><span class="size-1.5 rounded-full bg-muted/70"></span><span class="size-1.5 rounded-full bg-muted/40"></span>
                                    </div>
                                </div>
                            })}
                        </div>
                    </div>
                    {move || (new_below.get() > 0).then(|| view! {
                        <button on:click=move |_| { s.to_bottom(); new_below.set(0); } class="absolute bottom-3 left-1/2 -translate-x-1/2 btn-primary btn-sm rounded-full shadow-lg">
                            {format!("↓ {} new message{}", new_below.get(), if new_below.get() > 1 { "s" } else { "" })}
                        </button>
                    })}
                </div>
                {external.clone().map(|org| view! {
                    <div class="px-4 sm:px-6 pt-1">
                        <div class="mx-auto w-full max-w-[760px] rounded-xl bg-surface-2 px-3 py-2 flex items-center gap-2" role="note">
                            <Svg html=ic(ci::L_EYE, "size-3.5 shrink-0 text-warning") />
                            <p class="text-xs leading-[1.5] text-muted">{format!("{org} can see messages and files in this channel. Keep internal notes in a team channel.")}</p>
                        </div>
                    </div>
                })}
                <eu::SetupBanner />
                <Composer s=s parent=None placeholder=placeholder attach=true external=external.clone() />
            </section>
            <eu::Gate me=me_id.clone() />
            {move || s.privacy.get().then(|| view! {
                <eu::PrivacyPanel channel_id=cid_for_privacy.clone() other=privacy_other.clone() timer=s.timer close=Callback::new(move |_| s.privacy.set(false)) />
            })}

            {move || (s.panel.get() && !s.privacy.get() && s.thread.with(|t| t.is_none())).then(|| view! {
                <FilesPanel channel_id=cid_for_files.clone() channel_name=ch_label2.clone() version=Signal::derive(move || s.files_version.get()) close=Callback::new(move |_| s.panel.set(false)) open_image=s.open_image() local=Signal::derive(move || s.messages.get()) />
            })}
            {move || s.lightbox.get().map(|(items, start)| view! { <Lightbox items=items start=start close=Callback::new(move |_| s.lightbox.set(None)) /> })}

            {move || s.thread.with(|t| t.as_ref().map(|t| t.parent.id.clone())).map(|pid| { let label = ch_label3.clone(); let oi = open_image; view! {
                <aside class="w-full md:w-[360px] shrink-0 border-l border-line bg-surface flex flex-col fixed inset-0 md:static z-40">
                    <header class="min-h-[64px] shrink-0 border-b border-line pl-5 pr-3 py-3 flex items-center gap-2">
                        <div class="flex-1 min-w-0">
                            <h2 class="text-base font-semibold leading-[1.4]">"Thread"</h2>
                            <p class="text-xs leading-[1.5] text-muted truncate">{move || { let n = s.thread.with(|t| t.as_ref().map(|t| t.replies.len()).unwrap_or(0)) as i64; format!("{label} · {}", plural(n, "reply", "replies")) }}</p>
                        </div>
                        <button class="size-9 grid place-items-center rounded-full hover:bg-surface-2" on:click=move |_| s.thread.set(None) aria-label="Close thread"><Svg html=ic(ci::XCIRCLE_FILL, "size-4 text-fg") /></button>
                    </header>
                    {move || s.thread.get().and_then(|t| thread_recap(&t))}
                    <div class="flex-1 overflow-y-auto px-3 py-4 flex flex-col gap-1">
                        {move || {
                            let Some(t) = s.thread.get() else { return ().into_any() };
                            let seen_at = others_read.get().map(|x| ui::ms(&x));
                            let me = s.me.with_value(|m| m.id.clone());
                            let seen = move |m: &Msg| m.author.id == me && seen_at.map(|x| ui::ms(&m.created_at) <= x).unwrap_or(false);
                            let n = t.replies.len() as i64;
                            let ps = seen(&t.parent);
                            view! {
                                <MessageRow s=s m=t.parent.clone() compact=false seen=ps narrow=true on_thread=None />
                                {(n > 0).then(|| pill(plural(n, "reply", "replies"), false))}
                                {t.replies.into_iter().filter(|r| !s.hidden_ids.with(|h| h.contains(&r.id))).map(|r| { let sn = seen(&r); view! { <MessageRow s=s m=r compact=false seen=sn narrow=true on_thread=None /> } }).collect_view()}
                            }.into_any()
                        }}
                    </div>
                    <Composer s=s parent=Some(pid) placeholder="Reply in thread…".to_string() attach=false external=None />
                    {let _ = oi;}
                </aside>
            } })}

            {move || search.get().map(|k| view! {
                <SearchDialog close=Callback::new(move |_| search.set(None)) chats=(k == "all").then(|| s.nav.get_untracked()) known=s.nav.get_untracked()
                    scope=(k == "chat").then(|| (cid_for_search.clone(), ch_label4.clone())) />
            })}
            <Show when=move || new_channel.get()><NewChannelModal close=Callback::new(move |_| new_channel.set(false)) /></Show>
            {move || deleting.get().map(|item| { let open_id = cid_for_delete.clone(); let item_id = item.id.clone(); view! {
                <DeleteChannelDialog item=item close=Callback::new(move |_| deleting.set(None)) done=Callback::new(move |msg: String| {
                    deleting.set(None);
                    t.info(msg);
                    if item_id == open_id { go.with_value(|f| f("/chat".to_string())) } else { s.nav.update(|n| n.retain(|x| x.id != item_id)) }
                }) />
            } })}
            {let _ = ch3;}
        </div>
    }
}

fn pill(text: String, unread: bool) -> impl IntoView {
    let label = text.clone();
    view! {
        <div class="flex justify-center py-2.5" role="separator" aria-label=label data-unread-divider=unread.then_some("")>
            <span class=if unread { "px-3 py-1 rounded-full bg-surface-2 text-xs font-medium leading-[1.3] text-brand-text" } else { "px-3 py-1 rounded-full bg-surface-2 text-xs font-medium leading-[1.3] text-muted" }>{text}</span>
        </div>
    }
}

/// Recap at the top of a thread: what it's about and how far it got.
fn thread_recap(t: &Thread) -> Option<AnyView> {
    if t.replies.is_empty() { return None; }
    let first = |s: &str| -> String {
        let chars: Vec<(usize, char)> = s.char_indices().collect();
        for (i, (pos, c)) in chars.iter().enumerate() {
            if matches!(c, '.' | '!' | '?') && chars.get(i + 1).map(|x| x.1.is_whitespace()).unwrap_or(true) { return s[..pos + c.len_utf8()].trim().to_string(); }
        }
        s.trim().to_string()
    };
    let last = t.replies.iter().rev().find(|r| r.deleted_at.is_none() && !r.body.is_empty());
    let parts: Vec<String> = [Some(first(&t.parent.body)).filter(|x| !x.is_empty()), last.map(|l| format!("{}: {}", crate::first_name(&l.author.name), first(&l.body)))].into_iter().flatten().collect();
    let n = t.replies.len() + 1;
    Some(view! {
        <div class="shrink-0 bg-brand-subtle px-3 py-2.5 flex flex-col gap-1.5">
            <div class="flex items-center gap-1.5">
                <span class="rounded-full bg-brand-subtle px-2 py-0.5 text-xs font-medium leading-[1.3] text-brand-text">"✦ Recap"</span>
                <span class="text-xs leading-[1.5] text-muted">{format!("Summary · {n} messages")}</span>
            </div>
            <p class="text-xs leading-[1.5] text-fg line-clamp-3">{parts.join(" ")}</p>
        </div>
    }.into_any())
}

fn upload_card(s: S, u: Up, sending: bool, cancel: Callback<()>) -> AnyView {
    let label = type_label(&u.mime, &u.name);
    let key = u.key;
    match &u.status {
        UpSt::Error(e) => {
            let body = format!("{e}{}", if sending { " Your message is saved as a draft." } else { "" });
            recovery("error", ci::L_UPLOAD, format!("{} didn’t upload", u.name), Some(body), Some(view! {
                <button class="btn-secondary btn-sm" on:click=move |_| s.upload(key)>"Retry"</button>
                <button class="size-11 grid place-items-center rounded-full text-muted hover:text-fg" aria-label=format!("Remove {}", u.name) on:click=move |_| cancel.run(())><Svg html=ic(ci::L_X, "size-4") /></button>
            }.into_any())).into_any()
        }
        st => {
            let done = matches!(st, UpSt::Done(_));
            view! {
                <div class="w-full max-w-[380px] flex items-center gap-3 rounded-lg border border-hover bg-surface-2 pl-3 pr-3.5 py-3">
                    {type_badge(&label, false)}
                    <div class="flex-1 min-w-0 flex flex-col gap-1">
                        <p class="truncate text-sm leading-[1.5] font-semibold">{u.name.clone()}</p>
                        {(!done).then(|| view! { <div class="h-1 rounded-sm bg-track overflow-hidden" role="progressbar" aria-label=format!("Uploading {}", u.name)><div class="h-full w-1/2 bg-brand-soft animate-pulse"></div></div> })}
                        <p class="text-xs leading-[1.5] text-muted">{if done { format!("{} · {label} · ready", fmt_bytes(u.size)) } else { format!("Uploading · {}", fmt_bytes(u.size)) }}</p>
                    </div>
                    <button class="size-11 -mr-1 grid place-items-center rounded-full text-muted hover:text-fg hover:bg-surface" aria-label=if done { format!("Remove {}", u.name) } else { format!("Cancel upload of {}", u.name) } on:click=move |_| cancel.run(())>
                        <Svg html=ic(ci::L_X, "size-[18px]") /></button>
                </div>
            }.into_any()
        }
    }
}

/// A message on its way out: "Sending…", or "Not sent" with Retry.
fn outgoing(s: S, o: Out, connected: RwSignal<bool>) -> impl IntoView {
    let temp = o.temp;
    let err = o.status == "error";
    let status = o.status;
    view! {
        <div class="flex flex-col items-end gap-1 pt-2" aria-live="polite">
            <p class="text-xs leading-[1.5] text-faint flex items-center gap-1.5">
                {move || if status == "error" { "Not sent" } else if connected.get() { "Sending…" } else { "Waiting for connection…" }}<span class="text-sm font-semibold text-fg">"You"</span>
            </p>
            <div class="max-w-[min(560px,100%)] rounded-xl rounded-tr-[4px] bg-brand-subtle px-3 py-2 flex flex-col gap-2">
                {(!o.body.is_empty()).then(|| view! { <p class="text-sm leading-[1.5] whitespace-pre-wrap break-words">{o.body.clone()}</p> })}
                {o.card.as_ref().map(|c| view! { <div class="w-[min(380px,100%)] rounded-lg border border-hover bg-surface-2 px-3 py-2.5">{card_face(c, "")}</div> })}
                {move || s.uploads.with(|u| u.iter().filter(|x| o.keys.contains(&x.key)).cloned().collect::<Vec<_>>()).into_iter().map(|u| {
                    let key = u.key;
                    upload_card(s, u, true, Callback::new(move |_| {
                        s.drop_upload(key);
                        s.outbox.update(|ob| { for x in ob.iter_mut() { if x.temp == temp { x.keys.retain(|k| *k != key); } } ob.retain(|x| !x.body.is_empty() || !x.keys.is_empty() || x.card.is_some()); });
                        s.flush();
                    }))
                }).collect_view()}
            </div>
            {err.then(|| recovery("error", ci::L_X, "Message not sent".into(), Some(o.error.clone()), Some(view! {
                <button class="btn-secondary btn-sm" on:click=move |_| { s.outbox.update(|ob| if let Some(x) = ob.iter_mut().find(|x| x.temp == temp) { x.status = "waiting"; x.error.clear(); }); s.flush(); }>"Retry"</button>
            }.into_any())))}
        </div>
    }
}

// ───────────── A message ─────────────

#[component]
fn MessageRow(s: S, m: Msg, compact: bool, seen: bool, narrow: bool, on_thread: Option<Callback<()>>) -> impl IntoView {
    let t = toasts();
    let me = s.me.get_value();
    let users = s.users.get_value();
    let mine = m.author.id == me.id;
    let editing = RwSignal::new(false);
    let draft = RwSignal::new(m.body.clone());
    let picker = RwSignal::new(false);
    let time = ui::hh_mm(&m.created_at);
    let id = StoredValue::new(m.id.clone());
    let react = move |emoji: &'static str| {
        picker.set(false);
        spawn_local(async move {
            match api::post::<Msg, _>(&format!("/api/chat/messages/{}/react", id.get_value()), &json!({ "emoji": emoji })).await {
                Ok(m) => s.put(m),
                Err(e) => t.error(e.error),
            }
        });
    };
    let remove = move |_| {
        let mid = id.get_value();
        s.hidden_ids.update(|h| { h.insert(mid.clone()); });
        let m2 = mid.clone();
        // Kept outside the open chat, so switching chats within the Undo window still deletes it.
        PENDING_DELETES.with(|p| p.borrow_mut().insert(mid.clone()));
        set_timeout(move || {
            if !PENDING_DELETES.with(|p| p.borrow_mut().remove(&m2)) { return; }
            let m3 = m2.clone();
            spawn_local(async move {
                let r = api::post::<Msg, _>(&format!("/api/chat/messages/{m3}/delete"), &json!({})).await;
                // Only while that chat is still open.
                if s.hidden_ids.try_update(|h| { h.remove(&m3); }).is_some() { if let Ok(m) = r { s.put(m); } }
            });
        }, Duration::from_millis(6000));
        t.action("Message deleted", "Undo", false, move || {
            PENDING_DELETES.with(|p| p.borrow_mut().remove(&mid));
            s.hidden_ids.try_update(|h| { h.remove(&mid); });
        });
    };
    let enc_atts = StoredValue::new(m.e2ee.is_some().then(|| m.attachments.clone()));
    let save = move || {
        let body = draft.get_untracked();
        editing.set(false);
        if body.trim().is_empty() { return; }
        spawn_local(async move {
            // An encrypted message is edited with new ciphertext (its files keep their keys).
            let req = match enc_atts.get_value() {
                Some(atts) => match eu::sealed(&s.cid.get_value(), &body, &atts, &s.users.get_value()).await { Ok(v) => v, Err(e) => { t.error(e); return; } },
                None => json!({ "body": body }),
            };
            match api::post::<Msg, _>(&format!("/api/chat/messages/{}/edit", id.get_value()), &req).await {
                Ok(m) => s.put(m),
                Err(e) => t.error(e.error),
            }
        });
    };
    let mut grouped: Vec<(String, Vec<String>)> = vec![];
    for r in &m.reactions {
        match grouped.iter_mut().find(|g| g.0 == r.emoji) { Some(g) => g.1.push(r.user_id.clone()), None => grouped.push((r.emoji.clone(), vec![r.user_id.clone()])) }
    }
    let deleted = m.deleted_at.is_some();
    let lock = m.lock;
    let receipt = m.receipt.clone();
    let encrypted = m.e2ee.is_some();
    let expires = m.expires_at.clone();
    let body = m.body.clone();
    let has_body = !m.body.is_empty();
    let width = if narrow { "max-w-[calc(100%-44px)]" } else { "max-w-[min(560px,calc(100%-44px))]" };
    let bubble = match (mine, compact) {
        (true, false) => "rounded-xl px-3 py-2 flex flex-col gap-2 max-w-full bg-brand-subtle rounded-tr-[4px]",
        (true, true) => "rounded-xl px-3 py-2 flex flex-col gap-2 max-w-full bg-brand-subtle",
        (false, false) => "rounded-xl px-3 py-2 flex flex-col gap-2 max-w-full bg-surface-2 rounded-tl-[4px]",
        (false, true) => "rounded-xl px-3 py-2 flex flex-col gap-2 max-w-full bg-surface-2",
    };
    let rich_src = StoredValue::new((m.body.clone(), users.clone(), me.name.clone()));
    let edited = m.edited_at.is_some();
    let atts = m.attachments.clone();
    let ref_kind = m.ref_kind.clone();
    let cards = s.cards;
    let replies = m.replies;
    let me_id = me.id.clone();
    view! {
        <div class=format!("group flex gap-3 {} {}", if mine { "justify-end" } else { "" }, if compact { "pt-0.5" } else { "pt-2" })>
            {(!mine).then(|| view! {
                <div class="w-8 shrink-0">
                    {if !compact { view! { <Av name=m.author.name.clone() size=32 photo=m.author.photo.clone() /> }.into_any() } else { view! { <span class="hidden group-hover:block text-[11px] leading-[1.5] text-faint pt-2 tabular-nums">{time.clone()}</span> }.into_any() }}
                </div>
            })}
            <div class=format!("min-w-0 flex flex-col gap-1 {} {width}", if mine { "items-end" } else { "items-start" })>
                {(!compact).then(|| view! {
                    <p class="text-xs leading-[1.5] text-faint flex items-center gap-2">
                        {if mine { view! {
                            <span class="tabular-nums">{time.clone()}</span>
                            {expires.clone().map(|x| expiry(&x))}
                            {if encrypted { let st = receipt.clone().unwrap_or_else(|| "sent".into()); view! { <span class="flex items-center gap-1">{eu::ticks(&st, false)}{match st.as_str() { "read" => "Seen", "delivered" => "Delivered", _ => "Sent" }}</span> }.into_any() }
                             else { view! { <span class="flex items-center gap-1"><Svg html=ic(ci::READ_TICKS, if seen { "w-3.5 text-brand-text" } else { "w-3.5 text-faint" }) />{if seen { "Seen" } else { "Sent" }}</span> }.into_any() }}
                            <span class="text-sm leading-[1.5] font-semibold text-fg">"You"</span>
                        }.into_any() } else { view! {
                            <span class="text-sm leading-[1.5] font-semibold" style=format!("color:{}", name_color(&m.author.id))>{m.author.name.clone()}</span>
                            <span class="tabular-nums">{time.clone()}</span>
                            {expires.clone().map(|x| expiry(&x))}
                        }.into_any() }}
                    </p>
                })}
                <div class="relative max-w-full" data-encrypted=encrypted.then_some("")>
                    {move || if deleted { view! { <p class="rounded-xl bg-surface-2/60 px-3 py-2 text-sm italic text-muted">"This message was deleted."</p> }.into_any() }
                    else if lock == eu::WAITING || lock == eu::UNREADABLE { view! {
                        <p class="rounded-xl bg-surface-2/60 px-3 py-2 text-sm italic text-muted flex items-center gap-2" data-e2ee-lock=if lock == eu::WAITING { "waiting" } else { "unreadable" }>
                            {eu::lock_icon("size-3.5 shrink-0 text-subtle")}
                            {if lock == eu::WAITING { "Waiting for this message. It appears when the sender’s device shares its key." } else { "This message can’t be read on this device." }}
                        </p>
                    }.into_any() }
                    else if editing.get() { view! {
                        <form on:submit=move |e| { e.prevent_default(); save(); } class="space-y-1 w-[min(520px,70vw)]">
                            <textarea class="input text-sm" rows="2" prop:value=draft autofocus on:input=move |e| draft.set(event_target_value(&e))
                                on:keydown=move |e| { if e.key() == "Enter" && !e.shift_key() { e.prevent_default(); save(); } if e.key() == "Escape" { editing.set(false); } }></textarea>
                            <p class="text-xs text-muted">"Enter to save · Esc to cancel"</p>
                        </form>
                    }.into_any() } else { view! {
                        <div class=bubble>
                            {has_body.then(|| view! { <p class="text-sm leading-[1.5] whitespace-pre-wrap break-words text-fg">{rich_src.with_value(|(b, u, n)| rich_text(b, u, n))}{edited.then(|| view! { <span class="text-xs text-faint">" (edited)"</span> })}</p> })}
                            {(!atts.is_empty()).then(|| view! { <MessageAttachments items=atts.clone() open_image=s.open_image() /> })}
                            {ref_kind.clone().map(|k| { let mid = id.get_value(); view! { {move || message_card(&k, cards.with(|c| c.get(&mid).cloned()))} } })}
                        </div>
                    }.into_any() }}
                    {move || (!deleted && !editing.get() && lock != eu::WAITING && lock != eu::UNREADABLE).then(|| { let body = body.clone(); view! {
                        <div class=if mine { "absolute -top-4 z-10 hidden group-hover:flex group-focus-within:flex max-md:!hidden w-max gap-0.5 bg-surface-2 border border-hover rounded-lg p-1 right-2" } else { "absolute -top-4 z-10 hidden group-hover:flex group-focus-within:flex max-md:!hidden w-max gap-0.5 bg-surface-2 border border-hover rounded-lg p-1 left-2" }>
                            <button class="p-1.5 rounded hover:bg-surface text-subtle hover:text-fg" title="React" aria-label="Add reaction" on:click=move |_| picker.update(|v| *v = !*v)><Svg html=ic(ci::SMILE_FILL, "size-3.5") /></button>
                            {on_thread.map(|f| view! { <button class="p-1.5 rounded hover:bg-surface text-subtle hover:text-fg" title="Reply in thread" aria-label="Reply in thread" on:click=move |_| f.run(())><Svg html=ic(ci::CHAT_CIRCLE_FILL, "size-3.5") /></button> })}
                            {(mine && has_body).then(|| view! { <button class="p-1.5 rounded hover:bg-surface text-subtle hover:text-fg" title="Edit" aria-label="Edit message" on:click=move |_| { draft.set(body.clone()); editing.set(true); }><Svg html=ic(ci::PENCIL_FILL, "size-3.5") /></button> })}
                            {mine.then(|| view! { <button class="p-1.5 rounded hover:bg-surface text-delayed" title="Delete" aria-label="Delete message" on:click=remove><Svg html=ic(ci::TRASH_FILL, "size-3.5") /></button> })}
                        </div>
                    } })}
                    <Show when=move || picker.get()>
                        <div class="fixed inset-0 z-30" on:click=move |_| picker.set(false)></div>
                        <div class=if mine { "absolute top-full right-0 mt-1 z-40 flex w-max gap-1 bg-surface border border-line rounded-md shadow-lg p-1" } else { "absolute top-full left-0 mt-1 z-40 flex w-max gap-1 bg-surface border border-line rounded-md shadow-lg p-1" }>
                            {EMOJIS.into_iter().map(|e| view! { <button class="size-11 rounded hover:bg-surface-2 text-lg" on:click=move |_| react(e)>{e}</button> }).collect_view()}
                        </div>
                    </Show>
                </div>
                {(!grouped.is_empty()).then(|| view! {
                    <div class="flex flex-wrap gap-1.5">
                        {grouped.into_iter().map(|(emoji, ids)| {
                            let mine_r = ids.contains(&me_id);
                            let e: &'static str = EMOJIS.into_iter().find(|x| *x == emoji).unwrap_or("👍");
                            let known = EMOJIS.contains(&emoji.as_str());
                            view! {
                                <button on:click=move |_| if known { react(e) } aria-label=format!("{emoji} {}", ids.len())
                                    class=if mine_r { "relative before:absolute before:left-1/2 before:top-1/2 before:size-11 before:-translate-x-1/2 before:-translate-y-1/2 before:content-[''] px-2 py-0.5 rounded-full border text-xs leading-[1.5] flex items-center gap-1 border-selected bg-brand-subtle" } else { "relative before:absolute before:left-1/2 before:top-1/2 before:size-11 before:-translate-x-1/2 before:-translate-y-1/2 before:content-[''] px-2 py-0.5 rounded-full border text-xs leading-[1.5] flex items-center gap-1 border-transparent bg-surface-2" }>
                                    {emoji.clone()}<span class=if mine_r { "tabular-nums text-brand-text" } else { "tabular-nums text-muted" }>{ids.len()}</span>
                                </button>
                            }
                        }).collect_view()}
                    </div>
                })}
                {on_thread.filter(|_| replies > 0).map(|f| view! {
                    <button on:click=move |_| f.run(()) class="text-xs font-medium leading-[1.3] text-brand-text hover:underline py-0.5 max-md:min-h-11 max-md:text-[13px]">{plural(replies, "reply", "replies")}</button>
                })}
            </div>
        </div>
    }
}

/// A disappearing message: the time it has left.
fn expiry(at: &str) -> impl IntoView {
    let left = ((ui::ms(at) - js_sys::Date::now()) / 1000.0).max(0.0) as i64;
    view! { <span class="inline-flex items-center gap-0.5 tabular-nums" title="Disappearing message" data-expires=at.to_string()><Svg html=ic(ci::CLOCK_FILL, "size-3 text-subtle") />{eu::timer_short(left.max(1))}</span> }
}

// ───────────── Composer ─────────────

fn textarea_files(e: &web_sys::DataTransfer) -> Vec<web_sys::File> {
    let mut out = vec![];
    if let Some(list) = e.files() { for i in 0..list.length() { if let Some(f) = list.get(i) { out.push(f); } } }
    out
}

/// Editor box: text on top, toolbar below (attach, emoji, mention, formatting), hint and Send on the right.
#[component]
fn Composer(s: S, parent: Option<String>, placeholder: String, attach: bool, external: Option<String>) -> impl IntoView {
    let t = toasts();
    let full = parent.is_none();
    let draft_key = StoredValue::new(format!("fd:draft:{}:{}", s.cid.get_value(), parent.clone().unwrap_or_default()));
    let text = RwSignal::new(draft_get(&draft_key.get_value()));
    let parent = StoredValue::new(parent);
    let menu = RwSignal::new(false);
    let emoji = RwSignal::new(false);
    let picker = RwSignal::new(None::<bool>);
    let card = RwSignal::new(None::<Card>);
    let mention = RwSignal::new(None::<String>);
    let dragging = RwSignal::new(false);
    let last_typing = StoredValue::new(0.0f64);
    let area = NodeRef::<leptos::html::Textarea>::new();
    let media = NodeRef::<leptos::html::Input>::new();
    let doc = NodeRef::<leptos::html::Input>::new();
    let cam = NodeRef::<leptos::html::Input>::new();

    let grow = move || if let Some(el) = area.get_untracked() {
        let _ = el.set_attribute("style", "height:auto");
        let h = el.scroll_height().min(160);
        let _ = el.set_attribute("style", &format!("height:{h}px"));
    };
    request_animation_frame(grow);
    let set_text = move |v: String| {
        draft_set(&draft_key.get_value(), &v);
        let had = !text.get_untracked().trim().is_empty();
        if had != !v.trim().is_empty() { s.draft_tick.update(|n| *n += 1); }
        text.set(v);
        request_animation_frame(grow);
    };
    let caret = move || area.get_untracked().and_then(|el| el.selection_start().ok().flatten()).map(|c| c as usize);
    let on_change = move |v: String| {
        // UTF-16 caret → byte index.
        let c16 = caret().unwrap_or(v.encode_utf16().count());
        let mut bytes = v.len();
        let mut n = 0usize;
        for (i, ch) in v.char_indices() { if n >= c16 { bytes = i; break; } n += ch.len_utf16(); }
        let before = &v[..bytes];
        let m = before.rfind('@').and_then(|at| {
            let ok_start = at == 0 || before[..at].chars().last().map(|c| c.is_whitespace()).unwrap_or(true);
            let q = &before[at + 1..];
            (ok_start && q.chars().count() <= 30 && q.chars().all(|c| c.is_alphanumeric() || c == '_' || c == ' ')).then(|| q.to_string())
        });
        mention.set(m);
        set_text(v);
        let now = js_sys::Date::now();
        if now - last_typing.get_value() > 2000.0 {
            last_typing.set_value(now);
            let cid = s.cid.get_value();
            spawn_local(async move { let _ = api::post::<Value, _>(&format!("/api/chat/channels/{cid}/typing"), &json!({})).await; });
        }
    };
    let matches = move || mention.with(|m| m.as_ref().map(|q| { let q = q.to_lowercase(); s.users.with_value(|u| u.iter().filter(|x| x.name.to_lowercase().contains(&q)).take(6).cloned().collect::<Vec<_>>()) }).unwrap_or_default());
    let pick = move |u: UserLite| {
        let v = text.get_untracked();
        let c = caret().map(|c16| { let mut n = 0; let mut b = v.len(); for (i, ch) in v.char_indices() { if n >= c16 { b = i; break; } n += ch.len_utf16(); } b }).unwrap_or(v.len());
        let (before, after) = v.split_at(c);
        let start = before.rfind('@').unwrap_or(before.len());
        let next = format!("{}@{} {}", &before[..start], u.name, after);
        mention.set(None);
        set_text(next);
        if let Some(el) = area.get_untracked() { let _ = el.focus(); }
    };
    // Insert at the caret, or wrap the selection (bold, code).
    let insert = move |pre: &str, post: &str, fallback: &str| {
        let v = text.get_untracked();
        let to_byte = |c16: usize| { let mut n = 0; for (i, ch) in v.char_indices() { if n >= c16 { return i; } n += ch.len_utf16(); } v.len() };
        let (a, b) = area.get_untracked().map(|el| (el.selection_start().ok().flatten().map(|x| to_byte(x as usize)).unwrap_or(v.len()), el.selection_end().ok().flatten().map(|x| to_byte(x as usize)).unwrap_or(v.len()))).unwrap_or((v.len(), v.len()));
        let sel = if a < b { v[a..b].to_string() } else { fallback.to_string() };
        let next = format!("{}{pre}{sel}{post}{}", &v[..a], &v[b.max(a)..]);
        let start16 = v[..a].encode_utf16().count() + pre.encode_utf16().count();
        let end16 = start16 + sel.encode_utf16().count();
        on_change(next);
        request_animation_frame(move || if let Some(el) = area.get_untracked() { let _ = el.focus(); let _ = el.set_selection_range(start16 as u32, end16 as u32); });
    };
    let list_item = move || {
        let v = text.get_untracked();
        let at_start = caret().map(|c| c == 0 || v.encode_utf16().nth(c - 1) == Some('\n' as u16)).unwrap_or(v.is_empty());
        insert(if at_start { "• " } else { "\n• " }, "", "");
    };
    let has_files = move || s.tray.with(|t| !t.is_empty()) || card.with(|c| c.is_some());
    let send = move || {
        let body = text.get_untracked().trim().to_string();
        let files = attach && (s.tray.with_untracked(|t| !t.is_empty()) || card.with_untracked(|c| c.is_some()));
        if body.is_empty() && !files { return; }
        if !can_send() { return; }
        mention.set(None);
        match parent.get_value() {
            None => { s.submit(body, card.get_untracked()); card.set(None); set_text(String::new()); }
            Some(pid) => {
                set_text(String::new());
                let cid = s.cid.get_value();
                spawn_local(async move {
                    let mut req = match eu::sealed(&cid, &body, &[], &s.users.get_value()).await { Ok(v) => v, Err(e) => { text.try_set(body); t.error(e); return; } };
                    req["parentId"] = json!(pid);
                    match api::post::<Msg, _>(&format!("/api/chat/channels/{cid}/messages"), &req).await {
                        Ok(m) => s.put(m),
                        Err(e) => { text.try_set(body); t.error(e.error); }
                    }
                });
            }
        }
    };
    let pick_files = move |node: NodeRef<leptos::html::Input>| {
        let Some(el) = node.get_untracked() else { return };
        let mut out = vec![];
        if let Some(list) = el.files() { for i in 0..list.length() { if let Some(f) = list.get(i) { out.push(f); } } }
        el.set_value("");
        if !out.is_empty() { s.add_files(out); }
    };
    let on_pick = move |k: &'static str| {
        menu.set(false);
        match k {
            "task" => picker.set(Some(true)),
            "contract" => picker.set(Some(false)),
            "media" => if let Some(el) = media.get_untracked() { el.click() },
            "camera" => if let Some(el) = cam.get_untracked() { el.click() },
            _ => if let Some(el) = doc.get_untracked() { el.click() },
        }
    };
    let tool = |label: &'static str, active: Signal<bool>, inner: AnyView, f: Box<dyn Fn() + 'static>| view! {
        <button type="button" on:mousedown=|e| e.prevent_default() on:click=move |_| f() aria-label=label title=label
            class=move || if active.get() { "size-7 grid place-items-center rounded-md text-subtle hover:text-fg hover:bg-surface bg-brand-subtle border border-selected text-fg" } else { "size-7 grid place-items-center rounded-md text-subtle hover:text-fg hover:bg-surface" }>{inner}</button>
    };
    let off = Signal::derive(|| false);
    let items: [(&'static str, &'static str, &'static str, &'static str, &'static str, bool); 5] = [
        ("media", ci::L_LAYOUT_GRID, "text-brand-soft", "Photos", "PNG, JPG, GIF or WebP · sent in full quality", false),
        ("document", ci::L_FILE_CHECK, "text-delayed", "Document", "PDF, Office, ZIP, CSV and text", false),
        ("camera", ci::L_CAMERA, "text-delivered", "Camera", "Take a photo or scan a document", false),
        ("task", ci::L_KANBAN_SQUARE, "text-brand-soft", "Task", "Share a task card from any board", true),
        ("contract", ci::L_FILE_SIGNATURE, "text-brand-soft", "Contract or invoice", "Recipients see it only if they have access", false),
    ];
    let wrap = if full { "px-4 sm:px-6 pb-4 pt-2 relative" } else { "px-3 pb-4 pt-2 relative" };
    let external2 = external.clone();
    view! {
        <div class=move || format!("{wrap} {}", if dragging.get() { "after:absolute after:inset-x-6 after:-top-2 after:bottom-3 after:rounded-xl after:border-2 after:border-dashed after:border-focus after:bg-brand/5 after:pointer-events-none" } else { "" })
            on:dragover=move |e: web_sys::DragEvent| if attach && e.data_transfer().is_some() { e.prevent_default(); dragging.set(true); }
            on:dragleave=move |_| dragging.set(false)
            on:drop=move |e: web_sys::DragEvent| if attach { e.prevent_default(); dragging.set(false); if let Some(dt) = e.data_transfer() { let f = textarea_files(&dt); if !f.is_empty() { s.add_files(f); } } }>
            <div class=if full { "relative mx-auto w-full max-w-[760px]" } else { "relative" }>
                {attach.then(|| view! {
                    {move || { let tray = s.tray.get(); (!tray.is_empty()).then(|| view! {
                        <div class="flex flex-col gap-2 mb-2" aria-label="Attachments to send">
                            {s.uploads.with(|u| u.iter().filter(|x| tray.contains(&x.key)).cloned().collect::<Vec<_>>()).into_iter().map(|u| { let key = u.key; upload_card(s, u, false, Callback::new(move |_| s.drop_upload(key))) }).collect_view()}
                        </div>
                    }) }}
                })}
                {move || card.get().map(|c| view! {
                    <div class="mb-2 w-full max-w-[380px] flex items-center gap-2 rounded-lg border border-hover bg-surface-2 pl-3 pr-1 py-2" aria-label="Card to send">
                        {card_face(&c, "flex-1")}
                        <button type="button" class="size-11 grid place-items-center rounded-full text-muted hover:text-fg" aria-label=format!("Remove {}", c.title) on:click=move |_| card.set(None)><Svg html=ic(ci::L_X, "size-[18px]") /></button>
                    </div>
                })}
                {move || picker.get().map(|task| { let ext = external2.clone(); view! {
                    <RefPicker channel_id=s.cid.get_value() task=task external=ext pick=Callback::new(move |c: Card| { card.set(Some(c)); picker.set(None); if let Some(el) = area.get_untracked() { let _ = el.focus(); } }) close=Callback::new(move |_| picker.set(None)) />
                } })}
                {move || { let m = matches(); (!m.is_empty()).then(|| view! {
                    <div class="absolute bottom-full mb-1 left-3 card py-1 w-64 z-20">
                        {m.into_iter().map(|u| { let u2 = u.clone(); view! {
                            <button on:mousedown=move |e| { e.prevent_default(); pick(u2.clone()); } class="w-full flex items-center gap-2 px-3 h-11 text-sm hover:bg-surface-2"><Av name=u.name.clone() size=20 photo=u.photo.clone() />{u.name.clone()}</button>
                        } }).collect_view()}
                    </div>
                }) }}
                <div class="group/box rounded-xl border border-hover bg-surface-2 focus-within:border-focus focus-within:ring-2 focus-within:ring-focus/20 pl-3.5 pr-2.5 pt-3 pb-2 flex flex-col gap-2">
                    <textarea node_ref=area rows="1" prop:value=text placeholder=placeholder.clone() aria-label=placeholder.clone()
                        class="w-full resize-none outline-none text-sm leading-[1.5] max-h-40 bg-transparent placeholder:text-faint"
                        on:input=move |e| on_change(event_target_value(&e))
                        on:paste=move |e: web_sys::ClipboardEvent| if attach { if let Some(dt) = e.clipboard_data() { let f = textarea_files(&dt); if !f.is_empty() { e.prevent_default(); s.add_files(f); } } }
                        on:keydown=move |e| {
                            let m = matches();
                            if !m.is_empty() && (e.key() == "Enter" || e.key() == "Tab") { e.prevent_default(); pick(m[0].clone()); return; }
                            if e.key() == "Enter" && !e.shift_key() { e.prevent_default(); send(); }
                        }></textarea>
                    {attach.then(|| view! {
                        <input node_ref=media type="file" multiple hidden accept="image/png,image/jpeg,image/gif,image/webp" on:change=move |_| pick_files(media) />
                        <input node_ref=cam type="file" hidden accept="image/*" capture="environment" on:change=move |_| pick_files(cam) />
                        <input node_ref=doc type="file" multiple hidden accept=".pdf,.doc,.docx,.xlsx,.pptx,.zip,.csv,.txt,.md" on:change=move |_| pick_files(doc) />
                    })}
                    <div class="flex items-center gap-0.5">
                        {attach.then(|| view! {
                            <div class="relative">
                                {tool("Attach files", Signal::derive(move || menu.get()), view! { <Svg html=ic(ci::PLUS_CIRCLE_FILL, "size-4") /> }.into_any(), Box::new(move || menu.update(|v| *v = !*v)))}
                                <Show when=move || menu.get()>
                                    <div class="fixed inset-0 z-30" on:click=move |_| menu.set(false)></div>
                                    <div role="menu" aria-label="Attach" class="absolute bottom-full left-0 mb-2 z-40 w-[280px] rounded-xl border border-line-strong bg-surface-2 p-2 flex flex-col gap-0.5 shadow-[0_12px_32px_-4px_rgba(0,0,0,0.45)]">
                                        {items.into_iter().map(|(k, icon, color, title, sub, divider)| view! {
                                            <button role="menuitem" on:click=move |_| on_pick(k) class=if divider { "flex items-center gap-3 p-2 rounded text-left hover:bg-surface focus:bg-surface outline-none mt-1 relative before:absolute before:-top-1 before:inset-x-1 before:h-px before:bg-line" } else { "flex items-center gap-3 p-2 rounded text-left hover:bg-surface focus:bg-surface outline-none" }>
                                                <span class="size-8 rounded-full bg-surface grid place-items-center shrink-0"><Svg html=ic(icon, &format!("size-4 {color}")) /></span>
                                                <span class="text-xs leading-[1.5]"><span class="block text-fg">{title}</span><span class="block text-muted">{sub}</span></span>
                                            </button>
                                        }).collect_view()}
                                    </div>
                                </Show>
                            </div>
                        })}
                        <div class="relative">
                            {tool("Insert emoji", Signal::derive(move || emoji.get()), view! { <Svg html=ic(ci::SMILE_FILL, "size-4") /> }.into_any(), Box::new(move || emoji.update(|v| *v = !*v)))}
                            <Show when=move || emoji.get()>
                                <div class="fixed inset-0 z-30" on:click=move |_| emoji.set(false)></div>
                                <div class="absolute bottom-full left-0 mb-2 z-40 flex gap-1 rounded-md border border-line bg-surface p-1 shadow-lg">
                                    {EMOJIS.into_iter().map(|e| view! { <button type="button" class="size-11 rounded hover:bg-surface-2 text-lg" aria-label=format!("Insert {e}") on:click=move |_| { insert(e, "", ""); emoji.set(false); }>{e}</button> }).collect_view()}
                                </div>
                            </Show>
                        </div>
                        {tool("Mention someone", off, view! { <span class="text-sm font-semibold leading-none">"@"</span> }.into_any(), Box::new(move || insert("@", "", "")))}
                        {full.then(|| view! {
                            <span class="w-px h-4 bg-line mx-1.5" aria-hidden="true"></span>
                            {tool("Bold", off, view! { <span class="text-sm font-bold leading-none">"B"</span> }.into_any(), Box::new(move || insert("**", "**", "bold")))}
                            {tool("Code", off, view! { <span class="text-xs font-semibold leading-none">"</>"</span> }.into_any(), Box::new(move || insert("`", "`", "code")))}
                            {tool("Link", off, view! { <Svg html=ic(ci::LINK_FILL, "size-4") /> }.into_any(), Box::new(move || insert("https://", "", "")))}
                            {tool("List", off, view! { <Svg html=ic(ci::LIST_FILL, "size-4") /> }.into_any(), Box::new(list_item))}
                        })}
                        <span class="flex-1"></span>
                        {full.then(|| view! { <span class="hidden lg:block text-xs leading-[1.5] text-faint mr-2">"Enter to send · Shift + Enter for a new line"</span> })}
                        <button on:click=move |_| send() disabled=move || text.with(|t| t.trim().is_empty()) && !(attach && has_files())
                            class="h-8 pl-2.5 pr-3 rounded-lg bg-brand text-white text-xs font-medium leading-[1.3] flex items-center gap-1.5 hover:bg-brand-600 transition-colors disabled:bg-hover disabled:text-faint disabled:cursor-not-allowed shrink-0">
                            <Svg html=ic(ci::SEND_FILL, "size-3.5") />"Send"
                        </button>
                    </div>
                </div>
            </div>
        </div>
    }
}
