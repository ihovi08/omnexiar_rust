//! Chat pieces (src/components/chat): data shapes, formatting, rich text, avatars, attachments (Attachments.tsx),
//! shared cards (Cards.tsx), members (ChannelMembers.tsx) and the search / new channel / delete dialogs (ChatView.tsx).
use crate::api;
use crate::chat_icons::{self as ci, ic};
use crate::projects::Modal;
use crate::ui::{self, toasts, Svg};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::use_navigate;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;

// ───────────── Data ─────────────

#[derive(Clone, Deserialize, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Att {
    pub id: String, pub name: String, pub mime: String, pub kind: String, pub size: i64, pub duration_sec: Option<i64>,
    // === e2ee === an encrypted file's AES-GCM key and nonce (from inside its message)
    #[serde(default)] pub key: Option<String>,
    #[serde(default)] pub iv: Option<String>,
}
#[derive(Clone, Deserialize, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Reaction { pub emoji: String, pub user_id: String }
#[derive(Clone, Deserialize, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Author { pub id: String, pub name: String, pub avatar_color: String, #[serde(default)] pub photo: Option<String> }
#[derive(Clone, Deserialize, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Msg {
    pub id: String,
    pub channel_id: String,
    pub body: String,
    pub created_at: String,
    pub edited_at: Option<String>,
    pub deleted_at: Option<String>,
    pub parent_id: Option<String>,
    pub ref_kind: Option<String>,
    pub ref_id: Option<String>,
    pub author: Author,
    pub reactions: Vec<Reaction>,
    pub replies: i64,
    pub attachments: Vec<Att>,
    // === e2ee ===
    #[serde(default)]
    pub e2ee: Option<crate::e2ee::Cipher>,
    #[serde(default)]
    pub expires_at: Option<String>,
    #[serde(default)]
    pub receipt: Option<String>,
    /// e2ee_ui::PLAIN / OPENED / WAITING / UNREADABLE
    #[serde(skip)]
    pub lock: u8,
}
impl Msg {
    /// Changes when anything shown in the row changes (keys the rows, so untouched rows keep their state).
    pub fn sig(&self) -> String {
        let rx: Vec<String> = self.reactions.iter().map(|r| format!("{}{}", r.emoji, r.user_id)).collect();
        format!("{}|{:?}|{:?}|{}|{}|{}|{}|{:?}", self.id, self.edited_at, self.deleted_at, rx.join(","), self.replies, self.attachments.len(), self.lock, self.receipt)
    }
}
#[derive(Clone, Deserialize, PartialEq, Debug)]
pub struct PrevAtt { pub kind: String, pub name: Option<String> }
#[derive(Clone, Deserialize, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Preview { pub id: Option<String>, pub author: String, pub author_id: String, pub body: String, pub at: String, pub attachment: Option<PrevAtt>, #[serde(default)] pub e2ee: Option<crate::e2ee::Cipher> }
#[derive(Clone, Deserialize, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct NavItem {
    pub id: String,
    pub name: String,
    pub is_direct: bool,
    pub is_private: bool,
    pub other_user_id: Option<String>,
    pub avatar_color: Option<String>,
    #[serde(default)]
    pub photo: Option<String>,
    pub unread: i64,
    #[serde(default)]
    pub external: bool,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub always_pinned: bool,
    pub last: Option<Preview>,
    #[serde(default)]
    pub can_delete: bool,
}
#[derive(Clone, Deserialize, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct UserLite {
    pub id: String,
    pub name: String,
    pub avatar_color: String,
    #[serde(default)]
    pub photo: Option<String>,
    #[serde(default)]
    pub is_client: bool,
    #[serde(default)]
    pub can_dm: bool,
}
#[derive(Clone, Deserialize, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SharedInfo { pub org_name: String, pub client_names: Vec<String> }
#[derive(Clone, Deserialize, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ChannelInfo {
    pub id: String,
    pub name: String,
    pub topic: Option<String>,
    pub is_direct: bool,
    pub is_private: bool,
    pub other_user_id: Option<String>,
    #[serde(default)]
    pub photo: Option<String>,
    pub shared: Option<SharedInfo>,
}
#[derive(Clone, Deserialize, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Member { pub id: String, pub name: String, pub avatar_color: String, #[serde(default)] pub photo: Option<String> }
#[derive(Clone, Deserialize, PartialEq, Debug)]
pub struct MeLite { pub id: String, pub name: String }
#[derive(Clone, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub me: MeLite,
    pub manage_members: bool,
    pub channel: ChannelInfo,
    pub members: Vec<Member>,
    pub nav: Vec<NavItem>,
    pub online: Vec<String>,
    pub users: Vec<UserLite>,
    pub messages: Vec<Msg>,
    pub has_more: bool,
    pub last_read_at: Option<String>,
    pub others_read_at: Option<String>,
    pub file_count: i64,
    pub v: u64,
    // === e2ee ===
    #[serde(default)]
    pub notices: Vec<crate::e2ee_ui::Notice>,
    #[serde(default)]
    pub timer_sec: i64,
    #[serde(default = "yes")]
    pub can_create_channel: bool,
}
fn yes() -> bool { true }
#[derive(Clone, Deserialize, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Typing { pub user_id: String, pub name: String, #[serde(default)] pub photo: Option<String> }
#[derive(Clone, Deserialize, PartialEq, Debug)]
pub struct Thread { pub parent: Msg, pub replies: Vec<Msg> }
#[derive(Clone, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Poll {
    pub v: u64,
    pub typing: Vec<Typing>,
    pub others_read_at: Option<String>,
    pub messages: Option<Vec<Msg>>,
    pub file_count: Option<i64>,
    pub members: Option<Vec<Member>>,
    pub thread: Option<Thread>,
    // === e2ee ===
    #[serde(default)]
    pub notices: Option<Vec<crate::e2ee_ui::Notice>>,
    #[serde(default)]
    pub timer_sec: Option<i64>,
}
#[derive(Clone, Deserialize, Debug)]
pub struct NavPoll { pub nav: Vec<NavItem>, pub online: Vec<String> }
#[derive(Clone, Deserialize, PartialEq, Debug)]
pub struct Card { pub kind: String, pub id: String, pub title: String, pub sub: String, pub status: Option<String>, pub href: String }

pub const EMOJIS: [&str; 6] = ["👍", "❤️", "😂", "🎉", "👀", "✅"];

// ───────────── Formatting ─────────────

const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS_LONG: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

fn ymd_key(d: &js_sys::Date) -> (u32, u32, u32) { (d.get_full_year(), d.get_month(), d.get_date()) }
pub fn same_day(a: &str, b: &str) -> bool { ymd_key(&ui::date(a)) == ymd_key(&ui::date(b)) }
fn is_today(d: &js_sys::Date) -> bool { ymd_key(d) == ymd_key(&js_sys::Date::new_0()) }
fn is_yesterday(d: &js_sys::Date) -> bool {
    let y = js_sys::Date::new_0();
    y.set_date(y.get_date() - 1);
    ymd_key(d) == ymd_key(&y)
}
/// "Today" / "Yesterday" / "Monday, 7 December".
pub fn day_label(iso: &str) -> String {
    let d = ui::date(iso);
    if is_today(&d) { "Today".into() } else if is_yesterday(&d) { "Yesterday".into() } else {
        format!("{}, {} {}", DAYS[d.get_day() as usize], d.get_date(), MONTHS_LONG[d.get_month() as usize])
    }
}
/// The chat list time: "14:05", "Yesterday", "Mon", "7 Dec".
pub fn preview_time(iso: &str) -> String {
    let d = ui::date(iso);
    if is_today(&d) { return ui::hh_mm(iso); }
    if is_yesterday(&d) { return "Yesterday".into(); }
    if js_sys::Date::now() - d.get_time() < 6.0 * 86_400_000.0 { return DAYS[d.get_day() as usize][..3].to_string(); }
    ui::d_mmm(iso)
}
/// Files panel: "today", "yesterday", "Mon" this week, else "7 Dec".
pub fn when_short(iso: &str) -> String {
    let d = ui::date(iso);
    if is_today(&d) { "today".into() } else if is_yesterday(&d) { "yesterday".into() } else if this_week(iso) { DAYS[d.get_day() as usize][..3].to_string() } else { ui::d_mmm(iso) }
}
/// isThisWeek(…, { weekStartsOn: 1 }).
pub fn this_week(iso: &str) -> bool {
    let monday = |d: &js_sys::Date| {
        let m = js_sys::Date::new(&d.get_time().into());
        m.set_hours(0);
        m.set_minutes(0);
        m.set_seconds(0);
        m.set_milliseconds(0);
        m.set_date(m.get_date() - (d.get_day() + 6) % 7);
        m.get_time()
    };
    monday(&ui::date(iso)) == monday(&js_sys::Date::new_0())
}
/// "d MMM HH:mm" (search results).
pub fn d_mmm_hm(iso: &str) -> String { format!("{} {}", ui::d_mmm(iso), ui::hh_mm(iso)) }

pub fn fmt_bytes(n: i64) -> String {
    let n = n as f64;
    if n < 1024.0 { format!("{n} B") } else if n < 1048576.0 { format!("{} KB", (n / 1024.0).round()) } else if n < 1073741824.0 { format!("{:.1} MB", n / 1048576.0) } else { format!("{:.1} GB", n / 1073741824.0) }
}
pub fn type_label(mime: &str, name: &str) -> String {
    if mime == "application/pdf" { return "PDF".into(); }
    if mime.contains("wordprocessingml") { return "DOC".into(); }
    if mime == "text/csv" { return "CSV".into(); }
    if mime.contains("spreadsheetml") { return "XLS".into(); }
    if mime.contains("presentationml") { return "PPT".into(); }
    if mime == "application/zip" { return "ZIP".into(); }
    if let Some(sub) = mime.strip_prefix("image/") { return sub.to_uppercase().replace("JPEG", "JPG"); }
    if mime.starts_with("audio/") { return "VOICE".into(); }
    name.rsplit('.').next().unwrap_or("FILE").to_uppercase().chars().take(4).collect()
}
fn badge_tone(label: &str) -> &'static str {
    match label { "PDF" => "bg-delayed-bg text-delayed", "XLS" | "CSV" => "bg-delivered-bg text-delivered", "PPT" | "ZIP" => "bg-warning-bg text-warning", _ => "bg-brand-subtle text-brand-soft" }
}
pub fn type_badge(label: &str, small: bool) -> impl IntoView {
    let size = if small { "size-8 rounded-md text-xs leading-[1.5] font-normal tracking-normal" } else { "size-10 rounded text-xs leading-[1.3]" };
    view! { <span class=format!("shrink-0 grid place-items-center font-semibold {size} {}", badge_tone(label)) aria-hidden="true">{label.to_string()}</span> }
}
pub fn fmt_clock(sec: f64) -> String { format!("{}:{:02}", (sec / 60.0).floor() as i64, (sec % 60.0).floor() as i64) }
pub fn file_url(id: &str, download: bool) -> String { format!("/api/chat/files/{id}{}", if download { "?download=1" } else { "" }) }

const NAME_COLORS: [&str; 6] = ["#5ECFC6", "#B79CF7", "#F5A17A", "#5C9DF7", "#E9C46A", "#7DD3A8"];
pub fn name_color(id: &str) -> &'static str {
    let mut h: u32 = 0;
    for c in id.encode_utf16() { h = h.wrapping_mul(31).wrapping_add(c as u32); }
    NAME_COLORS[(h % 6) as usize]
}
pub fn plural(n: i64, one: &str, many: &str) -> String { format!("{n} {}", if n == 1 { one } else { many }) }

/// The tab is in the background: polls pause.
pub fn hidden() -> bool { document().hidden() }

// localStorage through Reflect (per-channel drafts), like the Next composer.
fn storage() -> Option<wasm_bindgen::JsValue> { js_sys::Reflect::get(&window(), &"localStorage".into()).ok().filter(|s| !s.is_null() && !s.is_undefined()) }
fn call(s: &wasm_bindgen::JsValue, f: &str, args: &[&str]) -> Option<wasm_bindgen::JsValue> {
    let func: js_sys::Function = js_sys::Reflect::get(s, &f.into()).ok()?.into();
    let arr = js_sys::Array::new();
    for a in args { arr.push(&(*a).into()); }
    func.apply(s, &arr).ok()
}
pub fn draft_get(key: &str) -> String { storage().and_then(|s| call(&s, "getItem", &[key])).and_then(|v| v.as_string()).unwrap_or_default() }
pub fn draft_set(key: &str, v: &str) {
    if let Some(s) = storage() {
        if v.trim().is_empty() { call(&s, "removeItem", &[key]); } else { call(&s, "setItem", &[key, v]); }
    }
}

// ───────────── Avatars ─────────────

/// Avatar.tsx: the grey disc with initials, and the presence dot when `online` is given.
#[component]
pub fn Av(#[prop(into)] name: String, size: u32, #[prop(optional, into)] online: Option<Signal<Option<bool>>>, #[prop(optional_no_strip)] photo: Option<String>) -> impl IntoView {
    let cls = if size <= 24 { "font-normal leading-[1.5]" } else if size <= 32 { "font-medium leading-[1.3]" } else { "font-semibold leading-[1.5]" };
    let font = if size <= 32 { 12 } else if size <= 40 { 14 } else { (size as f64 * 0.38).round() as u32 };
    view! {
        <span class="relative inline-flex shrink-0" title=name.clone()>
            <span class=format!("inline-flex items-center justify-center rounded-full text-ink select-none {cls}") style=format!("width:{size}px;height:{size}px;background:#CCCCCC;font-size:{font}px")>{crate::initials(&name)}</span>
            {photo.map(|src| { let failed = RwSignal::new(false); view! {
                <Show when=move || !failed.get()>
                    <img src=src.clone() alt="" loading="lazy" decoding="async" class="absolute inset-0 rounded-full object-cover" style=format!("width:{size}px;height:{size}px") on:error=move |_| failed.set(true) />
                </Show>
            } })}
            {move || online.and_then(|o| o.get()).map(|on| view! {
                <span class=if on { "absolute -right-0.5 -bottom-0.5 size-2.5 rounded-full ring-2 ring-surface bg-delivered" } else { "absolute -right-0.5 -bottom-0.5 size-2.5 rounded-full ring-2 ring-surface bg-line-strong" }></span>
            })}
        </span>
    }
}

pub fn channel_avatar(private: bool, size: u32) -> impl IntoView {
    let inner = format!("width:{}px;height:{}px", size as f64 * 0.42, size as f64 * 0.42);
    let svg = ic(if private { ci::LOCK_FILL } else { ci::HASH_FILL }, "").replacen("class=\"\"", &format!("style=\"{inner}\""), 1);
    view! {
        <span class="shrink-0 rounded-full bg-surface-2 grid place-items-center text-muted" style=format!("width:{size}px;height:{size}px") aria-hidden="true">
            <Svg html=svg />
        </span>
    }
}

// ───────────── Rich text ─────────────

/// Links, **bold**, `code` and @mentions of people in the workspace (RichText).
pub fn rich_text(text: &str, users: &[UserLite], me_name: &str) -> AnyView {
    let mut names: Vec<&str> = users.iter().map(|u| u.name.as_str()).collect();
    names.sort_by_key(|n| std::cmp::Reverse(n.len()));
    let mut out: Vec<AnyView> = vec![];
    let mut plain = String::new();
    let mut i = 0;
    let s = text;
    while i < s.len() {
        let rest = &s[i..];
        if rest.starts_with("http://") || rest.starts_with("https://") {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            let scheme = if rest.starts_with("https://") { 8 } else { 7 };
            if end > scheme {
                out.push(std::mem::take(&mut plain).into_any());
                let url = rest[..end].to_string();
                let href = url.clone();
                out.push(view! { <a href=href target="_blank" rel="noreferrer noopener" class="text-brand-text underline break-all">{url}</a> }.into_any());
                i += end;
                continue;
            }
        }
        if let Some(r) = rest.strip_prefix("**") {
            if let Some(close) = r.find("**") {
                let inner = &r[..close];
                if !inner.is_empty() && !inner.contains('*') && !inner.contains('\n') {
                    out.push(std::mem::take(&mut plain).into_any());
                    out.push(view! { <strong class="font-semibold">{inner.to_string()}</strong> }.into_any());
                    i += close + 4;
                    continue;
                }
            }
        }
        if let Some(r) = rest.strip_prefix('`') {
            if let Some(close) = r.find('`') {
                let inner = &r[..close];
                if !inner.is_empty() && !inner.contains('\n') {
                    out.push(std::mem::take(&mut plain).into_any());
                    out.push(view! { <code class="px-1 py-px rounded bg-ink/60 font-mono text-[13px]">{inner.to_string()}</code> }.into_any());
                    i += close + 2;
                    continue;
                }
            }
        }
        if let Some(r) = rest.strip_prefix('@') {
            if let Some(n) = names.iter().find(|n| r.starts_with(**n)) {
                out.push(std::mem::take(&mut plain).into_any());
                let cls = if *n == me_name { "text-brand-text font-semibold" } else { "text-brand-text" };
                out.push(view! { <span class=cls>{format!("@{n}")}</span> }.into_any());
                i += 1 + n.len();
                continue;
            }
        }
        let c = rest.chars().next().unwrap();
        plain.push(c);
        i += c.len_utf8();
    }
    out.push(plain.into_any());
    out.collect_view().into_any()
}

// ───────────── Small pieces ─────────────

pub fn recovery(tone: &'static str, icon: &'static str, title: String, body: Option<String>, actions: Option<AnyView>) -> impl IntoView {
    let tone_cls = match tone { "error" => "bg-surface-2 [&>svg]:text-delayed", "warning" => "bg-surface-2 [&>svg]:text-warning", _ => "bg-surface-2 [&>svg]:text-brand-text" };
    let color = match tone { "error" => "text-delayed", "warning" => "text-warning", _ => "text-brand-text" };
    view! {
        <div role=if tone == "error" { "alert" } else { "status" } class=format!("flex items-center gap-3 rounded-lg px-3.5 py-3 {tone_cls}")>
            <Svg html=ic(icon, &format!("size-[18px] shrink-0 {color}")) />
            <div class="flex-1 min-w-0 leading-[1.5]">
                <p class="text-sm font-semibold text-fg">{title}</p>
                {body.map(|b| view! { <div class="text-xs text-muted mt-0.5">{b}</div> })}
            </div>
            {actions.map(|a| view! { <div class="flex items-center gap-3 shrink-0">{a}</div> })}
        </div>
    }
}

/// Figma 404 — Not found, inside the app shell (a switched-off module or a chat you can't open).
pub fn not_found() -> impl IntoView {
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

/// The "raised" modal variant (Figma settings modal): no close button, 16px title.
#[component]
pub fn RaisedModal(#[prop(into)] title: String, close: Callback<()>, children: Children) -> impl IntoView {
    let esc = window_event_listener(leptos::ev::keydown, move |e| if e.key() == "Escape" { close.run(()) });
    on_cleanup(move || esc.remove());
    view! {
        <div class="fixed inset-0 z-[90] bg-black/60 backdrop-blur-[1px] grid place-items-center p-4 animate-[fade-in_.25s_ease-out]"
            on:mousedown=move |ev| if ev.target() == ev.current_target() { close.run(()) }>
            <div role="dialog" aria-modal="true" aria-label=title.clone() tabindex="-1" class="w-full outline-none max-h-[90vh] overflow-y-auto rounded-2xl bg-surface-2 border border-hover p-7 shadow-[0_24px_64px_rgb(0_0_0/0.55)] max-w-[480px]">
                <div class="flex items-start gap-3 mb-4">
                    <div class="flex-1 min-w-0 flex flex-col gap-1"><h2 class="text-base leading-[1.4] font-semibold">{title.clone()}</h2></div>
                </div>
                {children()}
            </div>
        </div>
    }
}

// ───────────── Attachments in messages ─────────────

#[component]
pub fn MessageAttachments(items: Vec<Att>, open_image: Callback<(Att, Vec<Att>)>) -> impl IntoView {
    let images: Vec<Att> = items.iter().filter(|a| a.kind == "IMAGE").cloned().collect();
    let files: Vec<Att> = items.iter().filter(|a| a.kind != "IMAGE" && a.kind != "AUDIO").cloned().collect();
    let voice: Vec<Att> = items.iter().filter(|a| a.kind == "AUDIO").cloned().collect();
    let n = images.len();
    let extra = n.saturating_sub(3);
    let caption = images.first().map(|f| format!("{}{} · {}", f.name, if n > 1 { format!(" and {} more", n - 1) } else { String::new() }, fmt_bytes(images.iter().map(|a| a.size).sum())));
    let shown: Vec<(usize, Att)> = images.iter().take(3).cloned().enumerate().collect();
    view! {
        <div class="flex flex-col gap-1.5 mt-1.5">
            {(n > 0).then(|| {
                let all = images.clone();
                view! {
                    <div class="flex flex-wrap gap-1.5">
                        {shown.into_iter().map(|(i, a)| {
                            let (all, a2) = (all.clone(), a.clone());
                            view! {
                                <button on:click=move |_| open_image.run((a2.clone(), all.clone())) aria-label=format!("Open {}", a.name)
                                    class=if n == 1 { "relative overflow-hidden rounded-lg bg-surface-2 border border-hover max-w-[380px] max-h-[280px]" } else { "relative overflow-hidden rounded-lg bg-surface-2 border border-hover w-[150px] h-[110px]" }>
                                    <img src=crate::e2ee_ui::att_src(&a, false) alt=a.name.clone() loading="lazy" class=if n == 1 { "block max-w-[380px] max-h-[280px] object-contain" } else { "block size-full object-cover" } />
                                    {(i == 2 && extra > 0).then(|| view! { <span class="absolute inset-0 bg-black/55 grid place-items-center text-xl leading-[1.3] font-semibold text-fg">{format!("+{extra}")}</span> })}
                                </button>
                            }
                        }).collect_view()}
                    </div>
                    <p class="text-xs leading-[1.5] text-muted">{caption.clone()}</p>
                }
            })}
            {voice.into_iter().map(|a| view! { <VoiceNote a=a /> }).collect_view()}
            {files.into_iter().map(file_card).collect_view()}
        </div>
    }
}

pub fn file_card(a: Att) -> impl IntoView {
    let label = type_label(&a.mime, &a.name);
    view! {
        <a href=crate::e2ee_ui::att_src(&a, true) download=a.name.clone() class="group/file w-full max-w-[380px] h-[60px] flex items-center gap-3 rounded-lg border border-hover bg-surface-2 pl-3 pr-3.5 hover:border-line-strong">
            {type_badge(&label, false)}
            <span class="flex-1 min-w-0 leading-[1.5]">
                <span class="block truncate text-sm font-semibold text-fg">{a.name.clone()}</span>
                <span class="block text-xs text-muted">{format!("{} · {label}", fmt_bytes(a.size))}</span>
            </span>
            <span aria-label="Download" class="contents"><Svg html=ic(ci::L_DOWNLOAD, "size-[18px] text-muted group-hover/file:text-fg") /></span>
        </a>
    }
}

fn js_get(el: &wasm_bindgen::JsValue, k: &str) -> Option<f64> { js_sys::Reflect::get(el, &k.into()).ok().and_then(|v| v.as_f64()) }
fn js_call0(el: &wasm_bindgen::JsValue, f: &str) {
    if let Ok(func) = js_sys::Reflect::get(el, &f.into()) {
        let func: js_sys::Function = func.into();
        let _ = func.call0(el);
    }
}

/// Figma voice message: play/pause, scrubber, elapsed / total and playback speed (VoiceNote).
#[component]
fn VoiceNote(a: Att) -> impl IntoView {
    let audio = NodeRef::<leptos::html::Audio>::new();
    let playing = RwSignal::new(false);
    let t = RwSignal::new(0.0f64);
    let dur = RwSignal::new(a.duration_sec.unwrap_or(0) as f64);
    let speed = RwSignal::new(1.0f64);
    let el = move || audio.get_untracked().map(wasm_bindgen::JsValue::from);
    let toggle = move |_| if let Some(e) = el() { if js_sys::Reflect::get(&e, &"paused".into()).ok().and_then(|v| v.as_bool()).unwrap_or(true) { js_call0(&e, "play") } else { js_call0(&e, "pause") } };
    let cycle = move |_| {
        let next = match speed.get_untracked() { s if s == 1.0 => 1.5, s if s == 1.5 => 2.0, _ => 1.0 };
        speed.set(next);
        if let Some(e) = el() { let _ = js_sys::Reflect::set(&e, &"playbackRate".into(), &next.into()); }
    };
    view! {
        <div class="w-[min(320px,100%)] flex items-center gap-2.5 rounded-lg border border-hover bg-surface-2 pl-1.5 pr-2 py-1.5">
            <audio node_ref=audio src=crate::e2ee_ui::att_src(&a, false) preload="metadata"
                on:loadedmetadata=move |_| if let Some(d) = el().and_then(|e| js_get(&e, "duration")).filter(|d| d.is_finite() && *d > 0.0) { dur.set(d) }
                on:timeupdate=move |_| if let Some(x) = el().and_then(|e| js_get(&e, "currentTime")) { t.set(x) }
                on:play=move |_| playing.set(true) on:pause=move |_| playing.set(false) on:ended=move |_| { playing.set(false); t.set(0.0); }></audio>
            <button type="button" on:click=toggle aria-label=move || if playing.get() { "Pause voice message" } else { "Play voice message" } class="size-11 -m-1 shrink-0 grid place-items-center rounded-full">
                <span class="size-8 rounded-full bg-brand text-white grid place-items-center">
                    {move || if playing.get() { view! { <Svg html=ic(ci::L_PAUSE, "size-3.5 fill-current") /> } } else { view! { <Svg html=ic(ci::L_PLAY, "size-3.5 fill-current ml-0.5") /> } }}
                </span>
            </button>
            <input type="range" min="0" max=move || dur.get().max(1.0).to_string() step="0.1" prop:value=move || t.get().min(if dur.get() > 0.0 { dur.get() } else { t.get() }).to_string()
                aria-label="Position in voice message" on:input=move |e| { let v: f64 = event_target_value(&e).parse().unwrap_or(0.0); t.set(v); if let Some(x) = el() { let _ = js_sys::Reflect::set(&x, &"currentTime".into(), &v.into()); } }
                class="flex-1 min-w-0 h-1 accent-[#5c9df7] cursor-pointer" />
            <span class="text-xs leading-[1.5] text-muted tabular-nums shrink-0">{move || if playing.get() || t.get() > 0.0 { fmt_clock(t.get()) } else { fmt_clock(dur.get()) }}</span>
            <button type="button" on:click=cycle aria-label=move || format!("Playback speed {}×", speed.get()) class="h-6 min-w-9 px-1.5 rounded-full bg-surface text-xs leading-[1.3] font-medium text-muted hover:text-fg tabular-nums shrink-0">{move || format!("{}×", speed.get())}</button>
        </div>
    }
}

/// Lightbox: the photo, previous / next and download.
#[component]
pub fn Lightbox(items: Vec<Att>, start: usize, close: Callback<()>) -> impl IntoView {
    let i = RwSignal::new(start);
    let n = items.len();
    let items = StoredValue::new(items);
    let key = window_event_listener(leptos::ev::keydown, move |e| {
        if e.key() == "ArrowRight" { i.update(|x| *x = (*x + 1).min(n - 1)) }
        if e.key() == "ArrowLeft" { i.update(|x| *x = x.saturating_sub(1)) }
    });
    on_cleanup(move || key.remove());
    let cur = move || items.with_value(|v| v[i.get().min(n - 1)].clone());
    view! {
        {move || { let a = cur(); view! {
            <Modal title=a.name.clone() size="lg" close=close description=format!("{} of {n} · {}", i.get() + 1, fmt_bytes(a.size))>
                <div class="rounded-lg bg-ink grid place-items-center min-h-[300px]">
                    <img src=crate::e2ee_ui::att_src(&a, false) alt=a.name.clone() class="max-h-[65vh] max-w-full object-contain" />
                </div>
                <div class="flex items-center gap-2 mt-3">
                    <button class="btn-ghost btn-sm" disabled=move || i.get() == 0 on:click=move |_| i.update(|x| *x = x.saturating_sub(1))>"Previous"</button>
                    <button class="btn-ghost btn-sm" disabled=move || i.get() + 1 >= n on:click=move |_| i.update(|x| *x = (*x + 1).min(n - 1))>"Next"</button>
                    <a class="btn-secondary btn-sm ml-auto" href=crate::e2ee_ui::att_src(&a, true) download=a.name.clone()><Svg html=ic(ci::L_DOWNLOAD, "size-3.5") />"Download"</a>
                </div>
            </Modal>
        } }}
    }
}

// ───────────── Files & media panel ─────────────

#[derive(Clone, Deserialize)]
struct MediaRow { id: String, name: String, size: i64, at: String }
#[derive(Clone, Deserialize)]
struct FileRow { id: String, name: String, mime: String, size: i64, at: String, author: String }
#[derive(Clone, Deserialize)]
struct LinkRow { url: String, at: String, author: String }
#[derive(Clone, Deserialize)]
struct Counts { media: i64, files: i64, links: i64 }
#[derive(Clone, Deserialize)]
struct Storage { used: i64, quota: i64 }
#[derive(Clone, Deserialize)]
struct FilesData { media: Vec<MediaRow>, files: Vec<FileRow>, counts: Counts, links: Vec<LinkRow>, storage: Option<Storage> }

fn file_rows(list: Vec<FileRow>) -> impl IntoView {
    list.into_iter().map(|f| {
        let label = type_label(&f.mime, &f.name);
        view! {
            <a href=file_url(&f.id, true) download=f.name.clone() class="group flex items-center gap-2.5 rounded hover:bg-surface-2 -mx-1 px-1 py-0.5">
                {type_badge(&label, true)}
                <span class="flex-1 min-w-0 text-xs leading-[1.5]"><span class="block truncate text-fg">{f.name.clone()}</span>
                    <span class="block text-muted">{format!("{} · {} · {}", fmt_bytes(f.size), crate::first_name(&f.author), when_short(&f.at))}</span></span>
                <span aria-label="Download" class="contents"><Svg html=ic(ci::L_DOWNLOAD, "size-4 text-muted group-hover:text-fg") /></span>
            </a>
        }
    }).collect_view()
}

/// Files in encrypted messages opened on this device (the server can't list them: their names and keys are inside
/// the messages): (file, sent at, author), newest first.
fn local_files(list: &[Msg]) -> Vec<(Att, String, String)> {
    let mut out: Vec<(Att, String, String)> = list.iter()
        .filter(|m| m.e2ee.is_some() && m.deleted_at.is_none() && m.lock == crate::e2ee_ui::OPENED)
        .flat_map(|m| m.attachments.iter().map(|a| (a.clone(), m.created_at.clone(), m.author.name.clone())).collect::<Vec<_>>())
        .collect();
    out.sort_by(|a, b| b.1.cmp(&a.1));
    out
}

fn local_file_rows(list: Vec<(Att, String, String)>) -> impl IntoView {
    list.into_iter().map(|(a, at, author)| {
        let label = type_label(&a.mime, &a.name);
        view! {
            <a href=crate::e2ee_ui::att_src(&a, true) download=a.name.clone() class="group flex items-center gap-2.5 rounded hover:bg-surface-2 -mx-1 px-1 py-0.5">
                {type_badge(&label, true)}
                <span class="flex-1 min-w-0 text-xs leading-[1.5]"><span class="block truncate text-fg">{a.name.clone()}</span>
                    <span class="block text-muted">{format!("{} · {} · {}", fmt_bytes(a.size), crate::first_name(&author), when_short(&at))}</span></span>
                <span aria-label="Download" class="contents"><Svg html=ic(ci::L_DOWNLOAD, "size-4 text-muted group-hover:text-fg") /></span>
            </a>
        }
    }).collect_view()
}

#[component]
pub fn FilesPanel(channel_id: String, #[prop(into)] channel_name: String, version: Signal<u32>, close: Callback<()>, open_image: Callback<(Att, Vec<Att>)>,
    /// The chat's messages on screen: their encrypted files are listed from here.
    #[prop(optional)] local: Option<Signal<Vec<Msg>>>) -> impl IntoView {
    let local_list = move || local.map(|l| l.with(|l| local_files(l))).unwrap_or_default();
    let data = RwSignal::new(None::<Result<FilesData, ()>>);
    let tab = RwSignal::new("media");
    let cid = channel_id.clone();
    let load = move || {
        let cid = cid.clone();
        spawn_local(async move {
            let r = api::get::<FilesData>(&format!("/api/chat/channels/{cid}/files")).await;
            data.try_set(Some(r.map_err(|_| ())));
        });
    };
    let load2 = load.clone();
    Effect::new(move |_| { version.get(); load2(); });
    let tabs = [("media", "Media"), ("files", "Files"), ("links", "Links")];
    view! {
        <aside aria-label="Files and media" class="w-full md:w-[360px] shrink-0 border-l border-line bg-surface flex flex-col fixed inset-0 md:static z-40 max-md:bg-ink">
            <header class="border-b border-line px-4 py-[18px] flex items-center gap-2">
                <p class="flex-1 text-xs leading-[1.3] font-medium">{format!("Shared in {channel_name}")}</p>
                <button class="size-11 -m-2 grid place-items-center rounded-full hover:bg-surface-2" on:click=move |_| close.run(()) aria-label="Close files and media">
                    <span class="size-4 rounded-full bg-muted text-surface grid place-items-center"><Svg html=ui::lucide_w(ui::lucide::X, "size-3", 3.0) /></span>
                </button>
            </header>
            <div role="tablist" aria-label="Files and media" class="flex gap-1 px-3 pt-3">
                {tabs.into_iter().map(|(k, l)| view! {
                    <button role="tab" aria-selected=move || (tab.get() == k).to_string() on:click=move |_| tab.set(k) class="p-2 pb-0 flex flex-col gap-2 min-h-11">
                        <span class="flex gap-1 text-xs whitespace-nowrap">
                            <span class=move || if tab.get() == k { "leading-[1.3] font-medium text-fg" } else { "leading-[1.3] font-medium text-muted" }>{l}</span>
                            <span class="leading-[1.3] text-muted">{move || { let lf = local_list(); let li = lf.iter().filter(|x| x.0.kind == "IMAGE").count() as i64; let lo = lf.len() as i64 - li;
                                data.with(|d| match d { Some(Ok(d)) => match k { "media" => d.counts.media + li, "files" => d.counts.files + lo, _ => d.counts.links }.to_string(), _ => String::new() }) }}</span>
                        </span>
                        <span class=move || if tab.get() == k { "h-0.5 w-full bg-brand-soft" } else { "h-0.5 w-full" }></span>
                    </button>
                }).collect_view()}
            </div>
            <div class="flex-1 overflow-y-auto pb-6">
                {move || match data.get() {
                    Some(Err(())) => { let load = load.clone(); view! { <div class="p-4">{recovery("error", ci::XCIRCLE_FILL, "Couldn’t load files".into(), Some("Check your connection.".into()),
                        Some(view! { <button class="btn-secondary btn-sm" on:click=move |_| load()>"Try again"</button> }.into_any()))}</div> }.into_any() }
                    None => view! { <div class="p-4"><crate::ui::Loader min_h="200px" /></div> }.into_any(),
                    Some(Ok(d)) => match tab.get() {
                        "media" => {
                            let lf = local_list();
                            // Photos from the server (unencrypted) and from encrypted messages opened here, newest first.
                            let mut rows: Vec<(Att, String)> = d.media.iter().map(|m| (Att { id: m.id.clone(), name: m.name.clone(), size: m.size, mime: "image/*".into(), kind: "IMAGE".into(), duration_sec: None, key: None, iv: None }, m.at.clone())).collect();
                            rows.extend(lf.iter().filter(|x| x.0.kind == "IMAGE").map(|x| (x.0.clone(), x.1.clone())));
                            rows.sort_by(|a, b| b.1.cmp(&a.1));
                            let media: Vec<Att> = rows.iter().map(|r| r.0.clone()).collect();
                            let groups: Vec<(&str, Vec<(Att, String)>)> = vec![
                                ("This week", rows.iter().filter(|m| this_week(&m.1)).cloned().collect::<Vec<_>>()),
                                ("Earlier", rows.iter().filter(|m| !this_week(&m.1)).cloned().collect::<Vec<_>>()),
                            ].into_iter().filter(|g| !g.1.is_empty()).collect();
                            let none = groups.is_empty();
                            let local_other: Vec<(Att, String, String)> = lf.into_iter().filter(|x| x.0.kind != "IMAGE").collect();
                            view! {
                                {groups.into_iter().map(|(label, items)| { let media = media.clone(); view! {
                                    <div class="px-4 pt-4 flex flex-col gap-1.5">
                                        <p class="text-xs leading-[1.3] font-semibold text-muted">{label}</p>
                                        <div class="grid grid-cols-3 gap-1.5">
                                            {items.into_iter().map(|(a, _)| { let media = media.clone(); let a2 = a.clone();
                                                view! { <button on:click=move |_| open_image.run((a2.clone(), media.clone())) class="aspect-square rounded-md overflow-hidden bg-surface-2" aria-label=format!("Open {}", a.name)>
                                                    <img src=crate::e2ee_ui::att_src(&a, false) alt=a.name.clone() loading="lazy" class="size-full object-cover" /></button> } }).collect_view()}
                                        </div>
                                    </div>
                                } }).collect_view()}
                                {none.then(|| view! { <p class="px-4 pt-4 text-xs text-muted">"No photos shared yet."</p> })}
                                <div class="px-4 pt-5 flex flex-col gap-2.5">
                                    <p class="text-xs leading-[1.3] font-semibold text-muted">"Recent files"</p>
                                    {if d.files.is_empty() && local_other.is_empty() { view! { <p class="text-xs text-muted">"No files shared yet."</p> }.into_any() } else {
                                        let n = 3usize.saturating_sub(local_other.len().min(3));
                                        view! { {local_file_rows(local_other.into_iter().take(3).collect())}{file_rows(d.files.iter().take(n).cloned().collect())} }.into_any() }}
                                </div>
                                {d.storage.map(|s| view! { <p class="px-4 pt-5 text-xs leading-[1.5] text-muted">{format!("Workspace storage · {} of {}", fmt_bytes(s.used), fmt_bytes(s.quota))}</p> })}
                            }.into_any()
                        }
                        "files" => { let lo: Vec<(Att, String, String)> = local_list().into_iter().filter(|x| x.0.kind != "IMAGE").collect(); view! { <div class="px-4 pt-4 flex flex-col gap-2.5">
                            {if d.files.is_empty() && lo.is_empty() { view! { <p class="text-xs text-muted">"No files shared yet."</p> }.into_any() } else { view! { {local_file_rows(lo)}{file_rows(d.files.clone())} }.into_any() }}
                        </div> }.into_any() },
                        _ => view! { <div class="px-4 pt-4 flex flex-col gap-2.5">
                            {d.links.iter().map(|l| view! {
                                <a href=l.url.clone() target="_blank" rel="noreferrer noopener" class="flex items-center gap-2.5 rounded hover:bg-surface-2 -mx-1 px-1 py-0.5">
                                    <span class="size-8 rounded-md bg-brand-subtle grid place-items-center shrink-0"><Svg html=ic(ci::L_LINK2, "size-4 text-brand-soft") /></span>
                                    <span class="flex-1 min-w-0 text-xs leading-[1.5]"><span class="block truncate text-fg">{l.url.trim_start_matches("https://").trim_start_matches("http://").to_string()}</span>
                                        <span class="block text-muted">{format!("{} · {}", crate::first_name(&l.author), when_short(&l.at))}</span></span>
                                </a>
                            }).collect_view()}
                            {d.links.is_empty().then(|| view! { <p class="text-xs text-muted">"No links shared yet."</p> })}
                        </div> }.into_any(),
                    },
                }}
            </div>
        </aside>
    }
}

// ───────────── Shared cards ─────────────

pub fn card_face(c: &Card, extra: &'static str) -> impl IntoView {
    let icon = match c.kind.as_str() { "TASK" => ci::L_KANBAN_SQUARE, "INVOICE" => ci::L_RECEIPT, _ => ci::L_FILE_TEXT };
    let sub = format!("{}{}", c.sub, c.status.as_ref().map(|s| format!(" · {s}")).unwrap_or_default());
    view! {
        <span class=format!("flex items-center gap-3 min-w-0 {extra}")>
            <span class="size-10 shrink-0 rounded bg-brand-subtle grid place-items-center"><Svg html=ic(icon, "size-4 text-brand-soft") /></span>
            <span class="flex-1 min-w-0 leading-[1.5]">
                <span class="block truncate text-sm font-semibold text-fg">{c.title.clone()}</span>
                <span class="block truncate text-xs text-muted">{sub}</span>
            </span>
        </span>
    }
}
fn noun(kind: &str) -> &'static str { match kind { "TASK" => "task", "INVOICE" => "invoice", _ => "contract" } }

/// The card on a message, as this viewer may see it (cards: message id → card, None = no access; missing = loading).
pub fn message_card(kind: &str, card: Option<Option<Card>>) -> AnyView {
    match card {
        None => view! { <div class="w-[min(380px,100%)] h-[60px] rounded-lg border border-hover grid place-items-center" aria-label=format!("Loading {}", noun(kind))><crate::ui::Loader size=24 min_h="58px" /></div> }.into_any(),
        Some(None) => view! {
            <div class="w-[min(380px,100%)] flex items-center gap-3 rounded-lg border border-hover bg-surface-2 px-3 py-2.5">
                <span class="size-10 shrink-0 rounded bg-surface grid place-items-center"><Svg html=ic(ci::L_LOCK, "size-4 text-muted") /></span>
                <span class="text-xs leading-[1.5] text-muted">{format!("A {} was shared here. You don’t have access to it.", noun(kind))}</span>
            </div>
        }.into_any(),
        Some(Some(c)) => view! { <A href=c.href.clone() attr:class="w-[min(380px,100%)] flex rounded-lg border border-hover bg-surface-2 px-3 py-2.5 hover:border-line-strong">{card_face(&c, "flex-1")}</A> }.into_any(),
    }
}

/// Pick a task, or a contract / invoice, the sender can open (RefPicker).
#[component]
pub fn RefPicker(channel_id: String, task: bool, external: Option<String>, pick: Callback<Card>, close: Callback<()>) -> impl IntoView {
    let kinds: Vec<&'static str> = if task { vec!["TASK"] } else { vec!["CONTRACT", "INVOICE"] };
    let kind = RwSignal::new(kinds[0]);
    let q = RwSignal::new(String::new());
    let items = RwSignal::new(None::<Vec<Card>>);
    let error = RwSignal::new(false);
    let attempt = RwSignal::new(0u32);
    let seq = StoredValue::new(0u32);
    Effect::new(move |_| {
        let (k, text) = (kind.get(), q.get());
        attempt.get();
        let cid = channel_id.clone();
        seq.update_value(|s| *s += 1);
        let mine = seq.get_value();
        let delay = if text.is_empty() { 0 } else { 200 };
        set_timeout(move || {
            if seq.try_get_value() != Some(mine) { return; }
            spawn_local(async move {
                let url = format!("/api/chat/channels/{cid}/shareables?kind={k}&q={}", js_sys::encode_uri_component(&text));
                match api::get::<Vec<Card>>(&url).await {
                    Ok(r) if seq.try_get_value() == Some(mine) => { items.try_set(Some(r)); error.try_set(false); }
                    Err(_) if seq.try_get_value() == Some(mine) => { error.try_set(true); }
                    _ => {}
                }
            });
        }, std::time::Duration::from_millis(delay));
    });
    let noun_now = move || if task { "task" } else { noun(kind.get()) };
    let multi = kinds.len() > 1;
    let description = match &external { Some(o) => format!("Recipients see it only if they have access. {o} won’t see internal items."), None => "Recipients see it only if they have access.".into() };
    view! {
        <Modal title=if task { "Share a task" } else { "Share a contract or invoice" } close=close description=description>
            {multi.then(|| view! {
                <div role="tablist" aria-label="Type" class="flex gap-1 mb-3">
                    {kinds.clone().into_iter().map(|k| view! {
                        <button role="tab" aria-selected=move || (kind.get() == k).to_string() on:click=move |_| { kind.set(k); items.set(None); }
                            class=move || if kind.get() == k { "h-9 px-3 rounded-full text-xs font-medium bg-brand-subtle text-brand-text border border-selected" } else { "h-9 px-3 rounded-full text-xs font-medium bg-surface-2 text-muted hover:text-fg" }>
                            {if k == "CONTRACT" { "Contracts" } else { "Invoices" }}
                        </button>
                    }).collect_view()}
                </div>
            })}
            <label class="relative block mb-3">
                <span class="sr-only">"Search"</span>
                <Svg html=ic(ci::L_SEARCH, "size-4 text-subtle absolute left-3 top-1/2 -translate-y-1/2") />
                <input class="input pl-9" autofocus prop:value=q on:input=move |e| q.set(event_target_value(&e))
                    placeholder=move || if kind.get() == "INVOICE" { "Search by invoice number…".to_string() } else { format!("Search {}s…", noun_now()) } />
            </label>
            <ul class="max-h-[340px] overflow-y-auto -mx-1 flex flex-col gap-0.5" aria-label=move || format!("{}s you can share", noun_now())>
                {move || if error.get() { view! {
                    <li class="px-2 py-4 text-sm text-delayed flex items-center gap-3">"Couldn’t load items."
                        <button type="button" class="btn-secondary btn-sm" on:click=move |_| { error.set(false); items.set(None); attempt.update(|n| *n += 1); }>"Try again"</button></li>
                }.into_any() } else { match items.get() {
                    None => view! { <li><crate::ui::SkelRows rows=3 avatar=true /></li> }.into_any(),
                    Some(list) if list.is_empty() => view! { <li class="px-2 py-4 text-sm text-muted">{if q.get().is_empty() { format!("No {}s you can share.", noun_now()) } else { "Nothing matches.".into() }}</li> }.into_any(),
                    Some(list) => list.into_iter().map(|c| { let c2 = c.clone(); view! {
                        <li><button type="button" on:click=move |_| pick.run(c2.clone()) class="w-full text-left rounded-lg px-1 py-1.5 hover:bg-surface-2 focus-visible:bg-surface-2">{card_face(&c, "")}</button></li>
                    } }).collect_view().into_any(),
                } }}
            </ul>
        </Modal>
    }
}

// ───────────── Members (ChannelMembers.tsx) ─────────────

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MemberRow { id: String, name: String, role: String, org: Option<String>, #[serde(default)] photo: Option<String> }
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MembersData { members: Vec<MemberRow>, candidates: Vec<MemberRow>, has_client: bool }

fn role_tag(role: &str) -> (&'static str, &'static str) {
    match role { "ADMIN" => ("Owner", "tag-progress"), "MANAGER" => ("Manager", "tag-new"), "FINANCE" => ("Finance", "tag-new"), "MEMBER" => ("Member", "tag-new"), "CLIENT" => ("Client", "tag-warning"), _ => ("Member", "tag-new") }
}

#[component]
pub fn ChannelMembers(channel_id: String, channel_name: String, close: Callback<()>) -> impl IntoView {
    let t = toasts();
    let data = RwSignal::new(None::<MembersData>);
    let error = RwSignal::new(None::<String>);
    let q = RwSignal::new(String::new());
    let pending = RwSignal::new(false);
    let cid = StoredValue::new(channel_id);
    let load = move || {
        spawn_local(async move {
            match api::get::<MembersData>(&format!("/api/chat/channels/{}/members", cid.get_value())).await {
                Ok(d) => { data.try_set(Some(d)); }
                Err(e) => { error.try_set(Some(if e.error.is_empty() { "Couldn’t load the members.".into() } else { e.error })); }
            }
        });
    };
    load();
    let run = move |url: String| {
        pending.set(true);
        spawn_local(async move {
            match api::post::<Value, _>(&url, &json!({})).await {
                Ok(v) => { if let Some(m) = v["ok"].as_str() { t.success(m); } q.try_set(String::new()); load(); }
                Err(e) => t.error(e.error),
            }
            pending.try_set(false);
        });
    };
    let add = move |uid: String| {
        pending.set(true);
        spawn_local(async move {
            match api::post::<Value, _>(&format!("/api/chat/channels/{}/members", cid.get_value()), &json!({ "userId": uid })).await {
                Ok(v) => { if let Some(m) = v["ok"].as_str() { t.success(m); } q.try_set(String::new()); load(); }
                Err(e) => t.error(e.error),
            }
            pending.try_set(false);
        });
    };
    // Your own row: leaving isn't done by removing yourself.
    let me_id = StoredValue::new(use_context::<RwSignal<Option<crate::Me>>>().and_then(|m| m.get_untracked()).map(|m| m.id).unwrap_or_default());
    let person = move |m: MemberRow, locked: bool| {
        let (label, cls) = role_tag(&m.role);
        let id = m.id.clone();
        view! {
            <li class="flex items-center gap-3 min-h-11">
                <Av name=m.name.clone() size=24 photo=m.photo.clone() />
                <span class="text-sm truncate">{m.name.clone()}</span>
                <span class=format!("{cls} shrink-0")>{label}</span>
                <span class="flex-1"></span>
                {if m.id == me_id.get_value() { view! { <span class="text-xs leading-[1.5] text-muted">"You"</span> }.into_any() }
                 else if locked { view! { <span class="flex items-center gap-1 text-xs leading-[1.5] text-muted"><Svg html=ic(ci::L_LOCK, "size-3") />"Always included"</span> }.into_any() }
                 else { view! { <button class="btn-ghost btn-sm" disabled=move || pending.get() aria-label=format!("Remove {}", m.name)
                    on:click=move |_| run(format!("/api/chat/channels/{}/members/{}/delete", cid.get_value(), id))>"Remove"</button> }.into_any() }}
            </li>
        }
    };
    view! {
        <Modal title=format!("Members of #{channel_name}") size="560" close=close>
            {move || error.get().map(|e| view! { <p role="alert" class="text-sm text-delayed">{e}</p> })}
            {move || (data.with(|d| d.is_none()) && error.with(|e| e.is_none())).then(|| view! { <crate::ui::SkelText lines=3 /> })}
            {move || data.get().map(|d| {
                let admins: Vec<MemberRow> = d.members.iter().filter(|m| m.role == "ADMIN").cloned().collect();
                let team: Vec<MemberRow> = d.members.iter().filter(|m| m.role != "ADMIN" && m.role != "CLIENT").cloned().collect();
                let clients: Vec<MemberRow> = d.members.iter().filter(|m| m.role == "CLIENT").cloned().collect();
                let org = clients.first().and_then(|c| c.org.clone());
                let has_client = d.has_client;
                let cands = d.candidates.clone();
                let org2 = org.clone();
                view! {
                    <div class="flex flex-col gap-5">
                        <div class="relative">
                            <Svg html=ic(ci::L_SEARCH, "size-4 absolute left-3 top-1/2 -translate-y-1/2 text-subtle") />
                            <input class="input pl-9" placeholder=format!("Add people from the team{}", org.as_ref().map(|o| format!(" or {o}")).unwrap_or_default()) aria-label="Add people"
                                prop:value=q on:input=move |e| q.set(event_target_value(&e)) />
                            {move || {
                                let term = q.get().trim().to_lowercase();
                                let matches: Vec<MemberRow> = if term.is_empty() { vec![] } else { cands.iter().filter(|c| c.name.to_lowercase().contains(&term) || c.org.as_deref().unwrap_or("").to_lowercase().contains(&term)).take(6).cloned().collect() };
                                (!matches.is_empty()).then(|| view! {
                                    <ul class="max-md:static max-md:mt-2 absolute z-10 left-0 right-0 top-full mt-1 rounded-xl bg-surface-2 border border-hover-strong shadow-xl p-1">
                                        {matches.into_iter().map(|c| { let (label, cls) = role_tag(&c.role); let id = c.id.clone(); view! {
                                            <li><button class="w-full flex items-center gap-2 rounded-lg px-2 h-11 text-sm hover:bg-hover text-left" disabled=move || pending.get() on:click=move |_| add(id.clone())>
                                                <Av name=c.name.clone() size=24 photo=c.photo.clone() />
                                                <span class="flex-1 truncate">{c.name.clone()}{c.org.clone().map(|o| view! { <span class="text-muted">{format!(" · {o}")}</span> })}</span>
                                                <span class=cls>{label}</span>
                                            </button></li>
                                        } }).collect_view()}
                                    </ul>
                                })
                            }}
                        </div>
                        {(!admins.is_empty()).then(|| view! {
                            <section aria-label="Owners">
                                <h3 class="text-xs leading-[1.5] text-muted mb-1"><span class="font-semibold text-fg">"Owners"</span>{if has_client { " · join every client chat automatically" } else { "" }}</h3>
                                <ul>{admins.into_iter().map(|m| person(m, has_client)).collect_view()}</ul>
                            </section>
                        })}
                        {(!team.is_empty()).then(|| view! {
                            <section aria-label="Team"><h3 class="text-xs leading-[1.5] font-semibold mb-1">"Team"</h3><ul>{team.into_iter().map(|m| person(m, false)).collect_view()}</ul></section>
                        })}
                        {(!clients.is_empty()).then(|| view! {
                            <section aria-label=org2.clone().unwrap_or("Client".into())><h3 class="text-xs leading-[1.5] font-semibold mb-1">{org2.clone().unwrap_or("Client".into())}</h3><ul>{clients.into_iter().map(|m| person(m, false)).collect_view()}</ul></section>
                        })}
                        <p class="rounded-lg bg-surface-2 px-3 py-2.5 flex gap-2 text-xs leading-[1.5] text-muted">
                            <Svg html=ic(ci::L_SHIELD_CHECK, "size-4 shrink-0 text-brand-text") />
                            "Client people only see the chats they’re added to. You can also add them to group chats, or they can message owners and managers directly."
                        </p>
                        <div class="flex justify-end"><button class="btn-primary btn-sm" on:click=move |_| close.run(())>"Done"</button></div>
                    </div>
                }
            })}
        </Modal>
    }
}

// ───────────── Search ─────────────

#[derive(Clone, Deserialize)]
struct HitAuthor { name: String }
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HitChannel { name: String, is_direct: bool }
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Hit { id: String, body: String, created_at: String, author: HitAuthor, channel: HitChannel, href: String }

/// Search from the chat list (chats by name + messages everywhere) or the header (messages in this chat only).
#[component]
pub fn SearchDialog(close: Callback<()>, chats: Option<Vec<NavItem>>, scope: Option<(String, String)>, #[prop(optional)] known: Vec<NavItem>) -> impl IntoView {
    let q = RwSignal::new(String::new());
    // Encrypted messages: matched on this device (the server only has their ciphertext), in chats still listed.
    let known = StoredValue::new(known);
    let local_hits = move |text: &str, sid: Option<&str>| -> Vec<Hit> {
        crate::e2ee::index_search(text, sid, 30).into_iter().filter_map(|e| known.with_value(|k| k.iter().find(|n| n.id == e.c).map(|n| Hit {
            href: format!("/chat/{}", e.c), id: e.id, body: e.t, created_at: e.at, author: HitAuthor { name: e.a },
            channel: HitChannel { name: n.name.clone(), is_direct: n.is_direct },
        }))).collect()
    };
    let res = RwSignal::new(Vec::<Hit>::new());
    let pending = RwSignal::new(false);
    let seq = StoredValue::new(0u32);
    let scope_id = scope.as_ref().map(|s| s.0.clone());
    Effect::new(move |_| {
        let text = q.get();
        let sid = scope_id.clone();
        seq.update_value(|s| *s += 1);
        let mine = seq.get_value();
        set_timeout(move || {
            if seq.try_get_value() != Some(mine) { return; }
            pending.try_set(true);
            spawn_local(async move {
                let url = format!("/api/chat/search?q={}{}", js_sys::encode_uri_component(&text), sid.as_ref().map(|s| format!("&channel={s}")).unwrap_or_default());
                let mut r = api::get::<Vec<Hit>>(&url).await.unwrap_or_default();
                if seq.try_get_value() != Some(mine) { return; }
                for h in local_hits(&text, sid.as_deref()) { if !r.iter().any(|x| x.id == h.id) { r.push(h); } }
                r.sort_by(|a, b| b.created_at.cmp(&a.created_at));
                r.truncate(50);
                res.try_set(r);
                pending.try_set(false);
            });
        }, std::time::Duration::from_millis(250));
    });
    let esc = window_event_listener(leptos::ev::keydown, move |e| if e.key() == "Escape" { close.run(()) });
    on_cleanup(move || esc.remove());
    let label = match &scope { Some((_, l)) => format!("Search in {l}"), None => "Search chats and messages".into() };
    let placeholder = match &scope { Some((_, l)) => format!("Search in {l}…"), None => "Search chats and messages…".into() };
    let chats = StoredValue::new(chats);
    view! {
        <div class="fixed inset-0 z-50 bg-black/60 flex justify-center items-start pt-24 p-4" on:click=move |_| close.run(())>
            <div class="card w-full max-w-xl" role="dialog" aria-label=label on:click=|e| e.stop_propagation()>
                <div class="p-3 border-b border-line flex items-center gap-2"><Svg html=ic(ci::SEARCH_FILL, "size-4 text-subtle") />
                    <input autofocus class="flex-1 outline-none text-sm bg-transparent" placeholder=placeholder prop:value=q on:input=move |e| q.set(event_target_value(&e)) />
                </div>
                <p class="px-4 pt-2 text-xs text-faint flex items-center gap-1" data-local-search=""><Svg html=ic(ci::LOCK_FILL, "size-3 text-subtle shrink-0") />"Encrypted messages are searched on this device"</p>
                <ul class="max-h-96 overflow-y-auto">
                    {move || {
                        let term = q.get().trim().to_lowercase();
                        let chat_hits: Vec<NavItem> = chats.with_value(|c| c.as_ref().filter(|_| !term.is_empty()).map(|c| c.iter().filter(|n| n.name.to_lowercase().contains(&term)).take(6).cloned().collect()).unwrap_or_default());
                        let hits = res.get();
                        let nothing = q.get().chars().count() >= 2 && !pending.get() && hits.is_empty() && chat_hits.is_empty();
                        view! {
                            {(!chat_hits.is_empty()).then(|| view! { <li class="px-4 pt-3 pb-1 text-xs font-medium leading-[1.3] text-faint">"Chats"</li> })}
                            {chat_hits.into_iter().map(|c| view! {
                                <li><A href=format!("/chat/{}", c.id) on:click=move |_| close.run(()) attr:class="flex items-center gap-2.5 px-4 py-2 hover:bg-surface-2">
                                    {if c.is_direct { view! { <Av name=c.name.clone() size=24 photo=c.photo.clone() /> }.into_any() } else { channel_avatar(c.is_private, 24).into_any() }}
                                    <span class="text-sm truncate">{c.name.clone()}</span>
                                </A></li>
                            }).collect_view()}
                            {(!hits.is_empty()).then(|| view! { <li class="px-4 pt-3 pb-1 text-xs font-medium leading-[1.3] text-faint">"Messages"</li> })}
                            {hits.into_iter().map(|m| view! {
                                <li><A href=m.href.clone() on:click=move |_| close.run(()) attr:class="block px-4 py-2 hover:bg-surface-2">
                                    <p class="text-xs text-muted">{format!("{} · {} · {}", if m.channel.is_direct { "Direct message".to_string() } else { format!("#{}", m.channel.name) }, m.author.name, d_mmm_hm(&m.created_at))}</p>
                                    <p class="text-sm truncate" data-id=m.id.clone()>{m.body.clone()}</p>
                                </A></li>
                            }).collect_view()}
                            {nothing.then(|| view! { <li class="px-4 py-6 text-sm text-muted text-center">"No results"</li> })}
                        }
                    }}
                </ul>
            </div>
        </div>
    }
}

// ───────────── New channel, delete channel ─────────────

#[component]
pub fn NewChannelModal(close: Callback<()>) -> impl IntoView {
    let name = RwSignal::new(String::new());
    let topic = RwSignal::new(String::new());
    let private = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let pending = RwSignal::new(false);
    let navigate = use_navigate();
    let submit = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        pending.set(true);
        let navigate = navigate.clone();
        spawn_local(async move {
            let body = json!({ "name": name.get_untracked(), "topic": topic.get_untracked(), "isPrivate": private.get_untracked() });
            match api::post::<Value, _>("/api/chat/channels", &body).await {
                Ok(v) => { close.run(()); navigate(&format!("/chat/{}", v["id"].as_str().unwrap_or_default()), Default::default()); }
                Err(e) => { error.try_set(Some(e.error)); }
            }
            pending.try_set(false);
        });
    };
    view! {
        <Modal title="Create a channel" close=close description="Channels are where your team talks about a project or topic.">
            <form on:submit=submit class="space-y-4">
                <div><label class="label" for="new-channel-name">"Name"</label>
                    <input id="new-channel-name" name="name" class="input" placeholder="e.g. payments-team" autofocus required prop:value=name
                        on:input=move |e| {
                            let v: String = event_target_value(&e).to_lowercase().split_whitespace().collect::<Vec<_>>().join("-");
                            let raw = event_target_value(&e).to_lowercase();
                            let spaced: String = raw.chars().map(|c| if c.is_whitespace() { '-' } else { c }).collect();
                            let _ = v;
                            name.set(spaced.chars().filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '_' || *c == '-').collect());
                        } /></div>
                <div><label class="label" for="new-channel-topic">"Topic (optional)"</label><input id="new-channel-topic" name="topic" class="input" prop:value=topic on:input=move |e| topic.set(event_target_value(&e)) /></div>
                <label class="flex items-center gap-2 text-sm"><input type="checkbox" name="isPrivate" class="accent-brand" prop:checked=private on:change=move |e| private.set(event_target_checked(&e)) />"Private — only invited people can see it"</label>
                {move || error.get().map(|e| view! { <p class="text-sm text-delayed">{e}</p> })}
                <div class="flex gap-2"><button class="btn-primary" disabled=move || pending.get()>"Create"</button><button type="button" class="btn-ghost" on:click=move |_| close.run(())>"Cancel"</button></div>
            </form>
        </Modal>
    }
}

/// Confirm deleting a channel you created: its messages and files go for everyone.
#[component]
pub fn DeleteChannelDialog(item: NavItem, close: Callback<()>, done: Callback<String>) -> impl IntoView {
    let pending = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let id = item.id.clone();
    view! {
        <RaisedModal title=format!("Delete #{}?", item.name) close=close>
            <p class="text-sm leading-[1.5] text-muted">"Its messages, threads and files are deleted for everyone in it. This can't be undone."</p>
            {move || error.get().map(|e| view! { <p class="text-sm text-delayed mt-3" role="alert">{e}</p> })}
            <div class="flex justify-end gap-3 mt-6">
                <button type="button" class="btn-ghost btn-sm" on:click=move |_| close.run(())>"Cancel"</button>
                <button type="button" class="btn-danger btn-sm" disabled=move || pending.get() on:click=move |_| {
                    pending.set(true);
                    let id = id.clone();
                    spawn_local(async move {
                        match api::post::<Value, _>(&format!("/api/chat/channels/{id}/delete"), &json!({})).await {
                            Ok(v) => done.run(v["ok"].as_str().unwrap_or("Channel deleted.").to_string()),
                            Err(e) => { error.try_set(Some(e.error)); pending.try_set(false); }
                        }
                    });
                }>{move || if pending.get() { "Deleting…" } else { "Delete channel" }}</button>
            </div>
        </RaisedModal>
    }
}

/// Card cache for a chat: message id → card as this viewer may see it (None = no access).
pub type Cards = RwSignal<HashMap<String, Option<Card>>>;
