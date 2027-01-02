//! Shared bits of the UI: icons (lucide-react and the board fill icons), toasts with Undo
//! (src/components/ui/feedback.tsx), and date/duration formatting (src/lib/utils.ts, date-fns formats).
use leptos::prelude::*;
use std::sync::Arc;

// ---------- icons ----------

/// Lucide icon bodies (24×24, stroke 2), same shapes as lucide-react.
#[allow(dead_code)]
pub mod lucide {
    pub const X: &str = r#"<path d="M18 6 6 18"/><path d="m6 6 12 12"/>"#;
    pub const CHECK: &str = r#"<path d="M20 6 9 17l-5-5"/>"#;
    pub const PLAY: &str = r#"<polygon points="6 3 20 12 6 21 6 3"/>"#;
    pub const SQUARE: &str = r#"<rect width="18" height="18" x="3" y="3" rx="2"/>"#;
    pub const AT_SIGN: &str = r#"<circle cx="12" cy="12" r="4"/><path d="M16 8v5a3 3 0 0 0 6 0v-1a10 10 0 1 0-4 8"/>"#;
    pub const SMILE: &str = r#"<circle cx="12" cy="12" r="10"/><path d="M8 14s1.5 2 4 2 4-2 4-2"/><line x1="9" x2="9.01" y1="9" y2="9"/><line x1="15" x2="15.01" y1="9" y2="9"/>"#;
    pub const SMILE_PLUS: &str = r#"<path d="M22 11v1a10 10 0 1 1-9-10"/><path d="M8 14s1.5 2 4 2 4-2 4-2"/><line x1="9" x2="9.01" y1="9" y2="9"/><line x1="15" x2="15.01" y1="9" y2="9"/><path d="M16 5h6"/><path d="M19 2v6"/>"#;
    pub const PAPERCLIP: &str = r#"<path d="m21.44 11.05-9.19 9.19a6 6 0 0 1-8.49-8.49l8.57-8.57A4 4 0 1 1 18 8.84l-8.59 8.57a2 2 0 0 1-2.83-2.83l8.49-8.48"/>"#;
    pub const CIRCLE_CHECK: &str = r#"<circle cx="12" cy="12" r="10"/><path d="m9 12 2 2 4-4"/>"#;
    pub const CIRCLE_X: &str = r#"<circle cx="12" cy="12" r="10"/><path d="m15 9-6 6"/><path d="m9 9 6 6"/>"#;
    pub const INFO: &str = r#"<circle cx="12" cy="12" r="10"/><path d="M12 16v-4"/><path d="M12 8h.01"/>"#;
    pub const DOWNLOAD: &str = r#"<path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" x2="12" y1="15" y2="3"/>"#;
    pub const SHIELD_CHECK: &str = r#"<path d="M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1z"/><path d="m9 12 2 2 4-4"/>"#;
    pub const PLUS: &str = r#"<path d="M5 12h14"/><path d="M12 5v14"/>"#;
    pub const KANBAN: &str = r#"<path d="M6 5v11"/><path d="M12 5v6"/><path d="M18 5v14"/>"#;
    pub const USER_PLUS: &str = r#"<path d="M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2"/><circle cx="9" cy="7" r="4"/><line x1="19" x2="19" y1="8" y2="14"/><line x1="22" x2="16" y1="11" y2="11"/>"#;
    pub const PENCIL: &str = r#"<path d="M21.174 6.812a1 1 0 0 0-3.986-3.987L3.842 16.174a2 2 0 0 0-.5.83l-1.321 4.352a.5.5 0 0 0 .623.622l4.353-1.32a2 2 0 0 0 .83-.497z"/><path d="m15 5 4 4"/>"#;
    pub const TAG: &str = r#"<path d="M12.586 2.586A2 2 0 0 0 11.172 2H4a2 2 0 0 0-2 2v7.172a2 2 0 0 0 .586 1.414l8.704 8.704a2.426 2.426 0 0 0 3.42 0l6.58-6.58a2.426 2.426 0 0 0 0-3.42z"/><circle cx="7.5" cy="7.5" r=".5" fill="currentColor"/>"#;
    pub const TRIANGLE_ALERT: &str = r#"<path d="m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3"/><path d="M12 9v4"/><path d="M12 17h.01"/>"#;
    pub const ZAP: &str = r#"<path d="M4 14a1 1 0 0 1-.78-1.63l9.9-10.2a.5.5 0 0 1 .86.46l-1.92 6.02A1 1 0 0 0 13 10h7a1 1 0 0 1 .78 1.63l-9.9 10.2a.5.5 0 0 1-.86-.46l1.92-6.02A1 1 0 0 0 11 14z"/>"#;
    pub const UNDO_2: &str = r#"<path d="M9 14 4 9l5-5"/><path d="M4 9h10.5a5.5 5.5 0 0 1 5.5 5.5a5.5 5.5 0 0 1-5.5 5.5H11"/>"#;
    pub const ARCHIVE: &str = r#"<rect width="20" height="5" x="2" y="3" rx="1"/><path d="M4 8v11a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8"/><path d="M10 12h4"/>"#;
    pub const TIMER: &str = r#"<line x1="10" x2="14" y1="2" y2="2"/><line x1="12" x2="15" y1="14" y2="11"/><circle cx="12" cy="14" r="8"/>"#;
    pub const USERS: &str = r#"<path d="M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2"/><circle cx="9" cy="7" r="4"/><path d="M22 21v-2a4 4 0 0 0-3-3.87"/><path d="M16 3.13a4 4 0 0 1 0 7.75"/>"#;
    pub const HASH: &str = r#"<line x1="4" x2="20" y1="9" y2="9"/><line x1="4" x2="20" y1="15" y2="15"/><line x1="10" x2="8" y1="3" y2="21"/><line x1="16" x2="14" y1="3" y2="21"/>"#;
    pub const COPY: &str = r#"<rect width="14" height="14" x="8" y="8" rx="2" ry="2"/><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"/>"#;
    pub const TRASH_2: &str = r#"<path d="M3 6h18"/><path d="M19 6v14c0 1-1 2-2 2H7c-1 0-2-1-2-2V6"/><path d="M8 6V4c0-1 1-2 2-2h4c1 0 2 1 2 2v2"/><line x1="10" x2="10" y1="11" y2="17"/><line x1="14" x2="14" y1="11" y2="17"/>"#;
    pub const LOCK: &str = r#"<rect width="18" height="11" x="3" y="11" rx="2" ry="2"/><path d="M7 11V7a5 5 0 0 1 10 0v4"/>"#;
    pub const LOCK_OPEN: &str = r#"<rect width="18" height="11" x="3" y="11" rx="2" ry="2"/><path d="M7 11V7a5 5 0 0 1 9.9-1"/>"#;
    pub const SETTINGS: &str = r#"<path d="M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2z"/><circle cx="12" cy="12" r="3"/>"#;
    pub const CALENDAR_DAYS: &str =r#"<path d="M8 2v4"/><path d="M16 2v4"/><rect width="18" height="18" x="3" y="4" rx="2"/><path d="M3 10h18"/><path d="M8 14h.01"/><path d="M12 14h.01"/><path d="M16 14h.01"/><path d="M8 18h.01"/><path d="M12 18h.01"/><path d="M16 18h.01"/>"#;
    pub const CHEVRON_LEFT: &str = r#"<path d="m15 18-6-6 6-6"/>"#;
    pub const CHEVRON_RIGHT: &str = r#"<path d="m9 18 6-6-6-6"/>"#;
    pub const CHEVRON_DOWN: &str = r#"<path d="m6 9 6 6 6-6"/>"#;
    pub const ARROW_UP_DOWN: &str = r#"<path d="m21 16-4 4-4-4"/><path d="M17 20V4"/><path d="m3 8 4-4 4 4"/><path d="M7 4v16"/>"#;
    pub const ARROW_DOWN_UP: &str = r#"<path d="m3 16 4 4 4-4"/><path d="M7 20V4"/><path d="m21 8-4-4-4 4"/><path d="M17 4v16"/>"#;
    pub const FILE_TEXT: &str = r#"<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/><path d="M10 9H8"/><path d="M16 13H8"/><path d="M16 17H8"/>"#;
    pub const CLOCK: &str = r#"<circle cx="12" cy="12" r="10"/><polyline points="12 6 12 12 16 14"/>"#;
    pub const ELLIPSIS: &str = r#"<circle cx="12" cy="12" r="1"/><circle cx="19" cy="12" r="1"/><circle cx="5" cy="12" r="1"/>"#;
    pub const DOLLAR_SIGN: &str = r#"<line x1="12" x2="12" y1="2" y2="22"/><path d="M17 5H9.5a3.5 3.5 0 0 0 0 7h5a3.5 3.5 0 0 1 0 7H6"/>"#;
    pub const SEARCH: &str = r#"<circle cx="11" cy="11" r="8"/><path d="m21 21-4.3-4.3"/>"#;
    pub const TRASH: &str =r#"<path d="M3 6h18"/><path d="M19 6v14c0 1-1 2-2 2H7c-1 0-2-1-2-2V6"/><path d="M8 6V4c0-1 1-2 2-2h4c1 0 2 1 2 2v2"/>"#;
}

/// A lucide icon with its classes (e.g. "size-4"), as lucide-react renders it.
pub fn lucide(body: &str, class: &str) -> String {
    lucide_w(body, class, 2.0)
}
pub fn lucide_w(body: &str, class: &str, width: f32) -> String {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="{width}" stroke-linecap="round" stroke-linejoin="round" class="{class}" aria-hidden="true">{body}</svg>"#
    )
}
/// A board fill icon (FillIcon) with its classes.
pub fn fill((vb, d): (&str, &str), class: &str) -> String {
    format!(r#"<svg viewBox="{vb}" fill="currentColor" aria-hidden="true" focusable="false" class="{class}"><path d="{d}"/></svg>"#)
}

/// Raw SVG markup in the page.
#[component]
pub fn Svg(#[prop(into)] html: String) -> impl IntoView {
    view! { <span class="contents" inner_html=html></span> }
}

// ---------- toasts ----------

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Info,
    Success,
    Error,
}

#[derive(Clone)]
pub struct Toast {
    id: u32,
    kind: Kind,
    message: String,
    action: Option<(String, Arc<dyn Fn() + Send + Sync>)>,
    /// None = stays until dismissed (Undo after a delete).
    ms: Option<u32>,
}

#[derive(Clone, Copy)]
pub struct Toasts(RwSignal<Vec<Toast>>, StoredValue<u32>);

impl Toasts {
    pub fn new() -> Self { Self(RwSignal::new(vec![]), StoredValue::new(0)) }
    fn push(&self, kind: Kind, message: String, action: Option<(String, Arc<dyn Fn() + Send + Sync>)>, ms: Option<u32>) {
        let id = self.1.get_value() + 1;
        self.1.set_value(id);
        self.0.update(|l| l.push(Toast { id, kind, message, action, ms }));
    }
    pub fn info(&self, m: impl Into<String>) { self.push(Kind::Info, m.into(), None, Some(4000)) }
    pub fn success(&self, m: impl Into<String>) { self.push(Kind::Success, m.into(), None, Some(4000)) }
    pub fn error(&self, m: impl Into<String>) { self.push(Kind::Error, m.into(), None, Some(10000)) }
    /// A message with an action button (Undo): 6 seconds, or until dismissed when `sticky`.
    pub fn action(&self, m: impl Into<String>, label: &str, sticky: bool, f: impl Fn() + Send + Sync + 'static) {
        self.push(Kind::Info, m.into(), Some((label.into(), Arc::new(f))), if sticky { None } else { Some(6000) })
    }
    fn dismiss(&self, id: u32) { self.0.update(|l| l.retain(|t| t.id != id)) }
}

pub fn toasts() -> Toasts { use_context::<Toasts>().expect("Toasts are provided by the shell") }

/// The toast stack (bottom right; above the tab bar on phones).
#[component]
pub fn ToastStack() -> impl IntoView {
    let t = toasts();
    view! {
        <div aria-live="polite" class="fixed z-[100] bottom-[calc(var(--mobile-chrome,72px)_+_8px)] md:bottom-6 left-1/2 -translate-x-1/2 md:left-auto md:right-6 md:translate-x-0 flex flex-col gap-2 w-[calc(100%-2rem)] max-w-sm">
            <For each=move || t.0.get() key=|x| x.id let:x>
                <ToastView t=x />
            </For>
        </div>
    }
}

#[component]
fn ToastView(t: Toast) -> impl IntoView {
    let all = toasts();
    let id = t.id;
    let hover = RwSignal::new(false);
    if let Some(ms) = t.ms {
        // Hovering pauses: the toast goes once the pointer has been away for the full time.
        let left = StoredValue::new(ms as i32);
        let h = set_interval_with_handle(
            move || {
                if !hover.get_untracked() {
                    left.update_value(|l| *l -= 250);
                    if left.get_value() <= 0 {
                        all.dismiss(id);
                    }
                }
            },
            std::time::Duration::from_millis(250),
        );
        if let Ok(h) = h {
            on_cleanup(move || h.clear());
        }
    }
    let (icon, color) = match t.kind {
        Kind::Success => (lucide::CIRCLE_CHECK, "text-delivered"),
        Kind::Error => (lucide::CIRCLE_X, "text-delayed"),
        Kind::Info => (lucide::INFO, "text-muted max-md:text-brand-text"),
    };
    view! {
        <div role=if t.kind == Kind::Error { "alert" } else { "status" } on:mouseenter=move |_| hover.set(true) on:mouseleave=move |_| hover.set(false) on:focusin=move |_| hover.set(true) on:focusout=move |_| hover.set(false)
            class="flex items-center gap-3 rounded-lg bg-surface text-white shadow-xl px-4 py-3 text-sm animate-[toast-in_.45s_var(--ease-spring)] max-md:rounded-xl max-md:bg-hover max-md:min-h-[52px] max-md:py-2 max-md:pr-2 max-md:text-[15px] max-md:leading-[1.5]">
            <Svg html=lucide(icon, &format!("size-4 shrink-0 max-md:size-5 {color}")) />
            <span class="flex-1">{t.message.clone()}</span>
            {t.action.clone().map(|(label, f)| view! {
                <button class="font-semibold text-muted hover:text-white underline-offset-2 hover:underline max-md:text-brand-text max-md:min-h-11 max-md:px-2"
                    on:click=move |_| { f(); all.dismiss(id); }>{label}</button>
            })}
            <button on:click=move |_| all.dismiss(id) aria-label="Dismiss" class="text-white/50 hover:text-white max-md:size-11 max-md:grid max-md:place-items-center max-md:-ml-2">
                <Svg html=lucide(lucide::X, "size-4") />
            </button>
        </div>
    }
}

// ---------- formatting ----------

/// formatDuration: "2h 05m", "45m", or "01:02:03" with seconds.
pub fn fmt_duration(total: i64, with_seconds: bool) -> String {
    let s = total.max(0);
    let (h, m, sec) = (s / 3600, (s % 3600) / 60, s % 60);
    if with_seconds {
        format!("{h:02}:{m:02}:{sec:02}")
    } else if h > 0 {
        format!("{h}h {m:02}m")
    } else {
        format!("{m}m")
    }
}

pub const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// "d MMM yyyy"
pub fn d_mmm_y(iso: &str) -> String {
    let d = date(iso);
    format!("{} {} {}", d.get_date(), MONTHS[d.get_month() as usize], d.get_full_year())
}
/// A server timestamp without a zone suffix is UTC (Prisma's storage), as the Next app reads it.
pub fn utc(s: &str) -> String {
    if s.ends_with('Z') || s.contains('+') { s.to_string() } else { format!("{s}Z") }
}

/// A server timestamp in the browser's time zone.
pub fn date(iso: &str) -> js_sys::Date { js_sys::Date::new(&wasm_bindgen::JsValue::from_str(iso)) }
pub fn ms(iso: &str) -> f64 { date(iso).get_time() }
/// "d MMM"
pub fn d_mmm(iso: &str) -> String {
    let d = date(iso);
    format!("{} {}", d.get_date(), MONTHS[d.get_month() as usize])
}
/// "HH:mm"
pub fn hh_mm(iso: &str) -> String {
    let d = date(iso);
    format!("{:02}:{:02}", d.get_hours(), d.get_minutes())
}
/// "yyyy-MM-dd" (local), for date inputs.
pub fn ymd(iso: &str) -> String {
    let d = date(iso);
    format!("{}-{:02}-{:02}", d.get_full_year(), d.get_month() + 1, d.get_date())
}
/// Local "yyyy-MM-ddTHH:mm" → ISO (UTC).
pub fn local_to_iso(local: &str) -> String {
    date(local).to_iso_string().into()
}
/// "Today", "Yesterday" or "d MMM" (the activity log's day headings).
pub fn day_label(iso: &str) -> String {
    let d = date(iso);
    let key = |x: &js_sys::Date| (x.get_full_year(), x.get_month(), x.get_date());
    let now = js_sys::Date::new_0();
    let y = js_sys::Date::new_0();
    y.set_date(now.get_date() - 1);
    if key(&d) == key(&now) {
        "Today".into()
    } else if key(&d) == key(&y) {
        "Yesterday".into()
    } else {
        d_mmm(iso)
    }
}
/// date-fns formatDistanceToNow(…, { addSuffix: true }).
pub fn ago(iso: &str) -> String {
    let secs = ((js_sys::Date::now() - ms(iso)) / 1000.0).max(0.0);
    let mins = (secs / 60.0).round();
    let s = if secs < 30.0 {
        "less than a minute".to_string()
    } else if mins < 2.0 {
        "1 minute".into()
    } else if mins < 45.0 {
        format!("{mins} minutes")
    } else if mins < 90.0 {
        "about 1 hour".into()
    } else if mins < 1440.0 {
        format!("about {} hours", (mins / 60.0).round())
    } else if mins < 2520.0 {
        "1 day".into()
    } else if mins < 43200.0 {
        format!("{} days", (mins / 1440.0).round())
    } else if mins < 86400.0 {
        format!("about {} months", (mins / 43200.0).round().max(1.0))
    } else if mins < 525600.0 {
        format!("{} months", (mins / 43200.0).round())
    } else {
        format!("about {} years", (mins / 525600.0).floor().max(1.0))
    };
    format!("{s} ago")
}

// ---------- confirm dialog ----------

/// The confirm dialog from src/components/ui/feedback.tsx (DesktopDialog in a small Modal).
#[component]
pub fn Confirm(
    #[prop(into)] title: String,
    #[prop(into)] body: String,
    confirm_label: &'static str,
    #[prop(optional)] danger: bool,
    /// Defaults to "Cancel".
    #[prop(optional)] cancel_label: Option<&'static str>,
    on_confirm: Callback<()>,
    on_cancel: Callback<()>,
) -> impl IntoView {
    // Phones: the same confirm as a bottom sheet (Figma Sheet/Confirm).
    if crate::mobile_shell::is_phone() {
        return view! {
            <crate::mobile_shell::ConfirmSheet title=title body=body confirm_label=confirm_label cancel_label=cancel_label.unwrap_or("Cancel") danger=danger
                on_confirm=Callback::new(move |_| on_confirm.run(())) on_cancel=on_cancel />
        }.into_any();
    }
    let did = dialog_focus(Some(on_cancel));
    view! {
        <div class="fixed inset-0 z-[90] bg-black/60 grid place-items-center p-4"
            on:mousedown=move |ev| if ev.target() == ev.current_target() { on_cancel.run(()) }>
            <div role="dialog" id=did aria-modal="true" aria-label=title.clone() tabindex="-1" class="w-full outline-none max-h-[90vh] overflow-y-auto card p-5 shadow-2xl max-w-sm">
                <div class="flex items-start justify-between gap-4 mb-4">
                    <div><h2 class="font-semibold text-xl leading-[1.3]">{title.clone()}</h2></div>
                    <button type="button" on:click=move |_| on_cancel.run(()) aria-label="Close" class="size-11 shrink-0 grid place-items-center rounded-full text-fg hover:bg-surface-2 -mr-2 -my-[9px]">
                        <Svg html=lucide_w(lucide::X, "size-5", 2.25) />
                    </button>
                </div>
                <form on:submit=move |e: leptos::ev::SubmitEvent| { e.prevent_default(); on_confirm.run(()); } class="space-y-4">
                    {(!body.is_empty()).then(|| view! { <div class="text-sm text-muted">{body.clone()}</div> })}
                    <div class="flex justify-end gap-2">
                        <button type="button" autofocus=danger class="btn-ghost" on:click=move |_| on_cancel.run(())>{cancel_label.unwrap_or("Cancel")}</button>
                        <button type="submit" autofocus=!danger class=if danger { "btn-danger" } else { "btn-primary" }>{confirm_label}</button>
                    </div>
                </form>
            </div>
        </div>
    }.into_any()
}

/// The prompt dialog from feedback.tsx: the confirm dialog with one text field. `on_confirm` gets the trimmed value.
#[component]
pub fn Prompt(
    #[prop(into)] title: String,
    #[prop(optional, into)] body: String,
    #[prop(optional, into)] placeholder: String,
    #[prop(optional, into)] value: String,
    confirm_label: &'static str,
    #[prop(optional)] danger: bool,
    /// A value is needed before confirming (default true).
    #[prop(default = true)] required: bool,
    on_confirm: Callback<String>,
    on_cancel: Callback<()>,
) -> impl IntoView {
    if crate::mobile_shell::is_phone() {
        let label = if placeholder.is_empty() { title.clone() } else { placeholder.clone() };
        return view! {
            <crate::mobile_shell::ConfirmSheet title=title body=body confirm_label=confirm_label danger=danger
                field=(label, value, required) on_confirm=on_confirm on_cancel=on_cancel />
        }.into_any();
    }
    let v = RwSignal::new(value);
    let invalid = move || required && v.with(|s| s.trim().is_empty());
    let did = dialog_focus(Some(on_cancel));
    view! {
        <div class="fixed inset-0 z-[90] bg-black/60 grid place-items-center p-4"
            on:mousedown=move |ev| if ev.target() == ev.current_target() { on_cancel.run(()) }>
            <div role="dialog" id=did aria-modal="true" aria-label=title.clone() tabindex="-1" class="w-full outline-none max-h-[90vh] overflow-y-auto card p-5 shadow-2xl max-w-sm">
                <div class="flex items-start justify-between gap-4 mb-4">
                    <div><h2 class="font-semibold text-xl leading-[1.3]">{title.clone()}</h2></div>
                    <button type="button" on:click=move |_| on_cancel.run(()) aria-label="Close" class="size-11 shrink-0 grid place-items-center rounded-full text-fg hover:bg-surface-2 -mr-2 -my-[9px]">
                        <Svg html=lucide_w(lucide::X, "size-5", 2.25) />
                    </button>
                </div>
                <form on:submit=move |e: leptos::ev::SubmitEvent| { e.prevent_default(); if !invalid() { on_confirm.run(v.get_untracked().trim().to_string()); } } class="space-y-4">
                    {(!body.is_empty()).then(|| view! { <div class="text-sm text-muted">{body.clone()}</div> })}
                    <input class="input" autofocus placeholder=placeholder.clone() aria-label=if placeholder.is_empty() { title.clone() } else { placeholder.clone() }
                        prop:value=v on:input=move |e| v.set(event_target_value(&e)) />
                    <div class="flex justify-end gap-2">
                        <button type="button" class="btn-ghost" on:click=move |_| on_cancel.run(())>"Cancel"</button>
                        <button type="submit" disabled=invalid class=if danger { "btn-danger" } else { "btn-primary" }>{confirm_label}</button>
                    </div>
                </form>
            </div>
        </div>
    }.into_any()
}

// ─── Dialog focus ──────────────────────────────────────────────────────────────────────────────────────────────────
// Every dialog (Modal, Confirm, Prompt, the task modals, phone sheets) behaves the same from the keyboard: focus moves
// in when it opens ([autofocus] / [data-autofocus] inside it, else the dialog itself), Tab and Shift+Tab stay inside,
// Escape closes it, and focus goes back to what opened it. Dialogs stack: only the top one answers the keyboard, so
// Escape in a confirm over a modal closes the confirm alone.

thread_local! {
    static DIALOG_STACK: std::cell::RefCell<Vec<u32>> = const { std::cell::RefCell::new(Vec::new()) };
    static DIALOG_SEQ: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}
const FOCUSABLE: &str = "a[href],button:not([disabled]),input:not([disabled]):not([type=hidden]),select:not([disabled]),textarea:not([disabled]),[tabindex]:not([tabindex='-1'])";

/// Call in the dialog component and put the returned id on its role="dialog" element. `on_escape`: None when the
/// dialog handles Escape itself.
pub fn dialog_focus(on_escape: Option<Callback<()>>) -> String {
    use wasm_bindgen::JsCast;
    let n = DIALOG_SEQ.with(|s| { let v = s.get() + 1; s.set(v); v });
    let id = format!("dlg-{n}");
    DIALOG_STACK.with(|s| s.borrow_mut().push(n));
    let opener = document().active_element();
    let id2 = id.clone();
    request_animation_frame(move || {
        let Some(root) = document().get_element_by_id(&id2) else { return };
        let target = root.query_selector("[data-autofocus],[autofocus]").ok().flatten().unwrap_or(root);
        if let Some(h) = target.dyn_ref::<web_sys::HtmlElement>() { let _ = h.focus(); }
    });
    let id3 = id.clone();
    let keys = window_event_listener(leptos::ev::keydown, move |e| {
        if DIALOG_STACK.with(|s| s.borrow().last().copied()) != Some(n) { return; }
        if e.key() == "Escape" {
            if let Some(f) = on_escape { e.prevent_default(); f.run(()); }
            return;
        }
        if e.key() != "Tab" { return; }
        let Some(root) = document().get_element_by_id(&id3) else { return };
        let Ok(list) = root.query_selector_all(FOCUSABLE) else { return };
        let items: Vec<web_sys::HtmlElement> = (0..list.length()).filter_map(|i| list.item(i))
            .filter_map(|x| x.dyn_into::<web_sys::HtmlElement>().ok())
            .filter(|h| h.offset_width() > 0 || h.offset_height() > 0).collect();
        let active = document().active_element();
        let root_h = root.dyn_ref::<web_sys::HtmlElement>();
        if items.is_empty() { e.prevent_default(); if let Some(r) = root_h { let _ = r.focus(); } return; }
        let (first, last) = (&items[0], &items[items.len() - 1]);
        let is = |h: &web_sys::HtmlElement| active.as_ref().is_some_and(|a| a == h.unchecked_ref::<web_sys::Element>());
        let inside = active.as_ref().is_some_and(|a| root.contains(Some(a)));
        let on_root = active.as_ref().is_some_and(|a| *a == root);
        if e.shift_key() {
            if !inside || on_root || is(first) { e.prevent_default(); let _ = last.focus(); }
        } else if !inside || is(last) { e.prevent_default(); let _ = first.focus(); }
    });
    on_cleanup(move || {
        keys.remove();
        DIALOG_STACK.with(|s| s.borrow_mut().retain(|x| *x != n));
        if let Some(h) = opener.and_then(|o| o.dyn_into::<web_sys::HtmlElement>().ok()) { if h.is_connected() { let _ = h.focus(); } }
    });
    id
}

/// `use:focus_now` on a field outside a dialog that should take focus each time it appears: the HTML autofocus
/// attribute only works once per page load.
pub fn focus_now(el: web_sys::Element) {
    request_animation_frame(move || if let Some(h) = wasm_bindgen::JsCast::dyn_ref::<web_sys::HtmlElement>(&el) { let _ = h.focus(); });
}
/// `use:focus_select`: the same, and selects the text (renames).
pub fn focus_select(el: web_sys::Element) {
    request_animation_frame(move || if let Some(i) = wasm_bindgen::JsCast::dyn_ref::<web_sys::HtmlInputElement>(&el) { let _ = i.focus(); i.select(); });
}

/// A page part that failed to load: the message and Try again (runs the load again).
pub fn load_error(message: impl Into<String>, retry: Callback<()>) -> impl IntoView {
    let m = message.into();
    view! {
        <div role="alert" class="card p-6 flex flex-col items-start gap-3">
            <p class="text-sm leading-[1.5] text-delayed">{m}</p>
            <button type="button" class="btn-secondary btn-sm" on:click=move |_| retry.run(())>"Try again"</button>
        </div>
    }
}

// ─── Loading ───────────────────────────────────────────────────────────────────────────────────────────────────────
// While a screen or part of one loads there is nothing to see: the space it will take stays empty, so nothing jumps
// when the content lands. Most screens never show it, because their data is loaded in the background (api.rs).
// The Skel* names stay for the places that used placeholder shapes (rows, cards, text, a page); each keeps roughly
// the height of what it stood for. Screen readers hear "Loading…" once.

/// An empty box of at least `min_h` (a CSS length) while something loads. `size` is kept for callers; unused.
#[component]
pub fn Loader(#[prop(default = 40)] size: u32, #[prop(into, default = "6rem".to_string())] min_h: String, #[prop(into, optional)] class: String) -> impl IntoView {
    let _ = size;
    view! {
        <div role="status" aria-busy="true" class=class style=format!("min-height:{min_h}")>
            <span class="sr-only">"Loading…"</span>
        </div>
    }
}

/// Where a list or table loads: the loader, as tall as the rows it stands for.
#[component]
pub fn SkelRows(#[prop(default = 6)] rows: usize, #[prop(optional)] avatar: bool) -> impl IntoView {
    let _ = avatar;
    view! { <Loader min_h=format!("{}px", (rows.max(2) * 56).min(448)) /> }
}

/// Where a grid of cards loads.
#[component]
pub fn SkelCards(#[prop(default = 4)] n: usize, #[prop(into, optional)] class: String) -> impl IntoView {
    let _ = (n, class);
    view! { <Loader min_h="140px" /> }
}

/// Where a block of text loads.
#[component]
pub fn SkelText(#[prop(default = 3)] lines: usize) -> impl IntoView {
    view! { <Loader size=32 min_h=format!("{}px", (lines.max(2) * 24).max(64)) /> }
}

/// A whole screen loading: the loader in the middle of the page.
#[component]
pub fn SkelPage(#[prop(default = "list")] kind: &'static str) -> impl IntoView {
    let _ = kind;
    view! { <div class="page"><Loader size=56 min_h="60vh" /></div> }
}
