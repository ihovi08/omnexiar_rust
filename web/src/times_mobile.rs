//! Times on phones (below md), from src/components/mobile/times/*: Figma Mobile Screens → Times. Section tabs and the
//! "All sections" sheet on every tab; Track, Calendar, Timesheet and Approvals get their own phone layouts
//! (times_mobile_track.rs, times_mobile_cal.rs, times_mobile_sheet.rs, times_mobile_approvals.rs) built from the same
//! endpoints as the desktop tabs. Shared pieces live here: section tabs, bottom sheets, the task picker, Sheet – Add
//! time, the period navigator, check rows and the pushed "Edit entry" screen. Tablets and desktop never render any of it.
//!
//! A child module of `times` (declared there with #[path]), so it reads the desktop tab's data types directly.
use super::*;
use crate::mobile_shell::{sheet_btn, timer_changed, use_pushed_bar, ConfirmSheet, PushedBar};
use leptos_router::hooks::use_navigate;
use wasm_bindgen::JsCast;

#[path = "times_mobile_approvals.rs"]
mod approvals;
#[path = "times_mobile_cal.rs"]
mod cal;
#[path = "times_mobile_sheet.rs"]
mod sheet;
#[path = "times_mobile_track.rs"]
mod track;

// ─── Layout tokens (components/mobile/times/ui.tsx) ─────────────────────────────────────────────────────────────

/// Figma Mobile cards: 16px radius, graphite, 1px line.
const M_CARD: &str = "w-full rounded-2xl bg-surface border border-line";
/// Figma Button M on phones (48px pill, 15px semibold).
const M_BTN_PRIMARY: &str = "inline-flex items-center justify-center gap-2 min-h-12 px-6 rounded-full text-[15px] leading-none font-semibold transition disabled:opacity-60 disabled:pointer-events-none bg-brand text-white active:bg-brand-600";
const M_BTN_SECONDARY: &str = "inline-flex items-center justify-center gap-2 min-h-12 px-6 rounded-full text-[15px] leading-none font-semibold transition disabled:opacity-60 disabled:pointer-events-none bg-surface-2 text-fg active:bg-hover";
/// Phone page column under the section tabs.
const M_PAGE: &str = "md:hidden w-full flex flex-col gap-4 px-4 pt-4 pb-6";
/// A primary action pinned above the tab bar + timer mini bar while the page scrolls.
const M_STICKY: &str = "sticky z-20 bottom-[calc(var(--mobile-chrome,72px)_+_12px)]";
/// Phone text field (48px pill on ink-2).
const M_FIELD: &str = "w-full h-12 rounded-full bg-ink-2 border border-line-strong px-4 text-base text-fg placeholder:text-faint outline-none focus:border-2 focus:border-focus";
const M_LABEL: &str = "text-[13px] leading-[1.3] font-medium";

// ─── Icons ──────────────────────────────────────────────────────────────────────────────────────────────────────

const CHECK_CIRCLE_FILL: &str = r#"<svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true" class="CLS"><path d="M8 1.5a6.5 6.5 0 1 0 0 13 6.5 6.5 0 0 0 0-13Zm2.85 5.35-3.5 3.5a.5.5 0 0 1-.7 0l-1.5-1.5a.5.5 0 1 1 .7-.7L7 9.29l3.15-3.14a.5.5 0 1 1 .7.7Z"/></svg>"#;
const WARN_FILL: &str = r#"<svg viewBox="0 0 16 16" aria-hidden="true" class="CLS"><path fill="currentColor" d="M7.13 1.5a1 1 0 0 1 1.74 0l6.5 11.5A1 1 0 0 1 14.5 14.5h-13a1 1 0 0 1-.87-1.5zM8 5.25a.75.75 0 0 0-.75.75v3.5a.75.75 0 0 0 1.5 0V6A.75.75 0 0 0 8 5.25M8 11a.9.9 0 1 0 0 1.8A.9.9 0 0 0 8 11" /></svg>"#;
const X_CIRCLE_FILL: &str = r#"<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true" class="CLS"><path d="M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20Zm3.53 12.47a.75.75 0 1 1-1.06 1.06L12 13.06l-2.47 2.47a.75.75 0 0 1-1.06-1.06L10.94 12 8.47 9.53a.75.75 0 0 1 1.06-1.06L12 10.94l2.47-2.47a.75.75 0 0 1 1.06 1.06L13.06 12l2.47 2.47Z"/></svg>"#;
const ELLIPSIS_FILL: &str = r#"<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><circle cx="5" cy="12" r="2"/><circle cx="12" cy="12" r="2"/><circle cx="19" cy="12" r="2"/></svg>"#;
const LAYOUT_GRID_FILL: &str = r#"<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true" class="size-5"><rect x="3" y="3" width="8" height="8" rx="1.5"/><rect x="13" y="3" width="8" height="8" rx="1.5"/><rect x="3" y="13" width="8" height="8" rx="1.5"/><rect x="13" y="13" width="8" height="8" rx="1.5"/></svg>"#;
const PLAY_FILL: &str = r#"<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true" class="CLS"><path d="M8 5.14v13.72a1 1 0 0 0 1.52.85l11.1-6.86a1 1 0 0 0 0-1.7L9.52 4.29A1 1 0 0 0 8 5.14Z"/></svg>"#;
const SQUARE_FILL: &str = r#"<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true" class="CLS"><rect x="3" y="3" width="18" height="18" rx="2"/></svg>"#;
const CHEVRON_DOWN_FILL: &str = r#"<svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true" class="CLS"><path d="m13.35 6.35-5 5a.5.5 0 0 1-.7 0l-5-5A.5.5 0 0 1 3 5.5h10a.5.5 0 0 1 .35.85Z"/></svg>"#;
// Lucide bodies for the "All sections" sheet.
const SHEET_ICON: &str = r#"<rect width="18" height="18" x="3" y="3" rx="2" ry="2"/><line x1="3" x2="21" y1="9" y2="9"/><line x1="3" x2="21" y1="15" y2="15"/><line x1="9" x2="9" y1="9" y2="21"/><line x1="15" x2="15" y1="9" y2="21"/>"#;
const CHART_COLUMN: &str = r#"<path d="M3 3v16a2 2 0 0 0 2 2h16"/><path d="M18 17V9"/><path d="M13 17V5"/><path d="M8 17v-3"/>"#;
const CALENDAR_RANGE: &str = r#"<rect width="18" height="18" x="3" y="4" rx="2"/><path d="M16 2v4"/><path d="M3 10h18"/><path d="M8 2v4"/><path d="M17 14h-6"/><path d="M13 18H7"/><path d="M7 14h.01"/><path d="M17 18h.01"/>"#;
const PLANE: &str = r#"<path d="M17.8 19.2 16 11l3.5-3.5C21 6 21.5 4 21 3c-1-.5-3 0-4.5 1.5L13 8 4.8 6.2c-.5-.1-.9.1-1.1.5l-.3.5c-.2.5-.1 1 .3 1.3L9 12l-2 3H4l-1 1 3 2 2 3 1-1v-3l3-2 3.5 5.3c.3.4.8.5 1.3.3l.5-.2c.4-.3.6-.7.5-1.2z"/>"#;
const SQUARE_CHECK: &str = r#"<rect width="18" height="18" x="3" y="3" rx="2"/><path d="m9 12 2 2 4-4"/>"#;
const WALLET: &str = r#"<path d="M19 7V4a1 1 0 0 0-1-1H5a2 2 0 0 0 0 4h15a1 1 0 0 1 1 1v4h-3a2 2 0 0 0 0 4h3a1 1 0 0 0 1-1v-2a1 1 0 0 0-1-1"/><path d="M3 5v14a2 2 0 0 0 2 2h15a1 1 0 0 0 1-1v-4"/>"#;
const RECEIPT: &str = r#"<path d="M4 2v20l2-1 2 1 2-1 2 1 2-1 2 1 2-1 2 1V2l-2 1-2-1-2 1-2-1-2 1-2-1-2 1Z"/><path d="M16 8h-6a2 2 0 1 0 0 4h4a2 2 0 1 1 0 4H8"/><path d="M12 17.5v-11"/>"#;
const USER: &str = r#"<path d="M19 21v-2a4 4 0 0 0-4-4H9a4 4 0 0 0-4 4v2"/><circle cx="12" cy="7" r="4"/>"#;

fn svg(tpl: &str, class: &str) -> String { tpl.replace("CLS", class) }

// ─── Dates ──────────────────────────────────────────────────────────────────────────────────────────────────────

/// en-GB style formats of a "yyyy-MM-dd" day: "%a %-d %b" → "Sun 20 Dec".
fn fmt_day(iso: &str, f: &str) -> String { nd(iso).format(f).to_string() }
/// "9 – 15 Dec" (month on both ends when the week spans two), as date-fns range() in MobileSheetTab.
fn week_range(a: &str, short: bool) -> String {
    let b = add_iso(a, 6);
    let sep = if short { "–" } else { " – " };
    if a[5..7] == b[5..7] { format!("{}{sep}{}", fmt_day(a, "%-d"), fmt_day(&b, "%-d %b")) } else { format!("{}{sep}{}", fmt_day(a, "%-d %b"), fmt_day(&b, "%-d %b")) }
}

// ─── Viewport ───────────────────────────────────────────────────────────────────────────────────────────────────

/// usePhone(): true below md (768px), following window resizes.
pub fn use_phone() -> Signal<bool> {
    let s = RwSignal::new(crate::mobile_shell::is_phone());
    let h = window_event_listener(leptos::ev::resize, move |_| {
        let v = crate::mobile_shell::is_phone();
        if s.get_untracked() != v { s.set(v); }
    });
    on_cleanup(move || h.remove());
    s.into()
}

/// The tabs with a phone layout of their own; the others keep their (responsive) desktop body under the section tabs.
pub fn has_phone_layout(tab: &str) -> bool { matches!(tab, "track" | "calendar" | "sheet" | "approvals") }

/// The phone body of Track, Calendar, Timesheet or Approvals, with the section tabs on top.
#[component]
pub fn PhoneTab(tab: Memo<String>, tabs: Tabs, desc: Signal<String>) -> impl IntoView {
    let tabs = StoredValue::new(tabs);
    move || {
        let t = tabs.get_value();
        match tab.get().as_str() {
            "calendar" => view! { <cal::CalendarPhone tabs=t desc=desc /> }.into_any(),
            "sheet" => view! { <sheet::SheetPhone tabs=t desc=desc /> }.into_any(),
            "approvals" => view! { <approvals::ApprovalsPhone tabs=t /> }.into_any(),
            _ => view! { <track::TrackPhone tabs=t desc=desc /> }.into_any(),
        }
    }
}

// ─── Section tabs (Shell/Section tabs 2549:507) + Sheet – All sections ─────────────────────────────────────────

fn section_icon(key: &str) -> String {
    let body = match key {
        "track" => lucide::TIMER,
        "calendar" => lucide::CALENDAR_DAYS,
        "sheet" => SHEET_ICON,
        "reports" => CHART_COLUMN,
        "team" => lucide::USERS,
        "planning" => CALENDAR_RANGE,
        "timeoff" => PLANE,
        "approvals" => SQUARE_CHECK,
        "payroll" => WALLET,
        _ => RECEIPT,
    };
    icon(body, "")
}

/// MobileSectionTabs: the sideways-scrolling tab row (edge fades, active tab centred) with the grid button that
/// opens every section in a sheet, and the section's one-line description under it.
#[component]
pub fn SectionTabs(tabs: Tabs, #[prop(into)] active: String, #[prop(into)] description: Signal<String>) -> impl IntoView {
    let mut items: Vec<(String, String, String, i64)> = vec![];
    for k in &tabs.mine { items.push((k.clone(), format!("/timesheet?tab={k}"), label(k).to_string(), 0)); }
    if tabs.expenses { items.push(("expenses".into(), "/expenses".into(), "My expenses".into(), 0)); }
    for k in &tabs.team { items.push((k.clone(), format!("/timesheet?tab={k}"), label(k).to_string(), if k == "approvals" { tabs.waiting } else { 0 })); }
    let open = RwSignal::new(false);
    let nav = NodeRef::<leptos::html::Nav>::new();
    let edges = RwSignal::new((false, false));
    let measure = move || {
        if let Some(el) = nav.get_untracked() {
            let (l, w, sw) = (el.scroll_left(), el.client_width(), el.scroll_width());
            let e = (l > 2, l + w < sw - 2);
            if edges.get_untracked() != e { edges.set(e); }
        }
    };
    Effect::new(move |_| {
        if let Some(el) = nav.get() {
            // Centre the active tab so the tabs either side stay readable.
            if let Ok(Some(a)) = el.query_selector("[aria-current='page']") {
                if let Ok(a) = a.dyn_into::<web_sys::HtmlElement>() {
                    el.set_scroll_left(a.offset_left() - (el.client_width() - a.offset_width()) / 2);
                }
            }
            measure();
        }
    });
    let rs = window_event_listener(leptos::ev::resize, move |_| measure());
    on_cleanup(move || rs.remove());
    let rows = items.clone();
    let active2 = active.clone();
    view! {
        <div class="md:hidden">
            <div class="sticky top-0 z-30 h-[45px] flex items-stretch bg-ink border-b border-line">
                <div class="relative min-w-0 flex-1">
                    <nav node_ref=nav aria-label="Times sections" on:scroll=move |_| measure()
                        class="flex items-stretch gap-1 overflow-x-auto [scrollbar-width:none] [&::-webkit-scrollbar]:hidden h-full pl-1 pr-2">
                        {items.into_iter().map(|(key, href, text, count)| {
                            let on = key == active;
                            view! {
                                <a href=href aria-current=on.then_some("page")
                                    class=if on { "relative h-11 shrink-0 flex items-center gap-1.5 px-3 text-sm leading-[1.5] font-semibold whitespace-nowrap transition-colors text-brand-text" } else { "relative h-11 shrink-0 flex items-center gap-1.5 px-3 text-sm leading-[1.5] font-semibold whitespace-nowrap transition-colors text-muted active:text-fg" }>
                                    {text}
                                    {(count > 0).then(|| view! { <span class="min-w-5 h-5 px-1.5 rounded-full grid place-items-center bg-brand text-white text-xs font-normal tabular-nums">{count}</span> })}
                                    {on.then(|| view! { <span aria-hidden="true" class="absolute inset-x-0 bottom-0 h-0.5 bg-brand"></span> })}
                                </a>
                            }
                        }).collect_view()}
                    </nav>
                    <span aria-hidden="true" class=move || if edges.get().0 { "pointer-events-none absolute top-0 bottom-px left-0 w-12 bg-gradient-to-r from-ink via-ink/80 to-transparent transition-opacity duration-300 opacity-100" } else { "pointer-events-none absolute top-0 bottom-px left-0 w-12 bg-gradient-to-r from-ink via-ink/80 to-transparent transition-opacity duration-300 opacity-0" }></span>
                    <span aria-hidden="true" class=move || if edges.get().1 { "pointer-events-none absolute top-0 bottom-px right-0 w-16 bg-gradient-to-l from-ink via-ink/80 to-transparent transition-opacity duration-300 opacity-100" } else { "pointer-events-none absolute top-0 bottom-px right-0 w-16 bg-gradient-to-l from-ink via-ink/80 to-transparent transition-opacity duration-300 opacity-0" }></span>
                </div>
                <div class="shrink-0 pl-2 pr-1 flex items-center bg-ink">
                    <button type="button" on:click=move |_| open.set(true) aria-label="All Times sections" aria-haspopup="dialog" class="size-11 grid place-items-center">
                        <span class="size-9 grid place-items-center rounded-full active:bg-surface-2" inner_html=LAYOUT_GRID_FILL></span>
                    </button>
                </div>
            </div>
            {move || { let d = description.get(); (!d.is_empty()).then(|| view! { <p class="px-4 pt-2 text-[13px] leading-[1.5] text-muted">{d}</p> }) }}
            <Show when=move || open.get()>
                {
                    let rows = rows.clone();
                    let active = active2.clone();
                    let close = Callback::new(move |_| open.set(false));
                    view! {
                        <MSheet on_close=close title="Times" caption="All sections" cancel_label="Cancel">
                            {rows.into_iter().map(|(key, href, text, count)| {
                                let value = (count > 0).then(|| format!("{count} waiting"));
                                view! { <MRow label=text icon=section_icon(&key) href=href value=value.unwrap_or_default() selected=key == active close=close /> }
                            }).collect_view()}
                        </MSheet>
                    }
                }
            </Show>
        </div>
    }
}

// ─── Sheets (components/mobile/Sheet.tsx) ───────────────────────────────────────────────────────────────────────

/// A bottom sheet: dims the page, slides up, closes on backdrop tap, Escape, the close button, Cancel or a swipe down
/// on the grabber. `header`: "close" (title, caption, ⓧ), "form" (Cancel · centred title) or "plain" (17px title).
#[component]
pub(super) fn MSheet(
    on_close: Callback<()>,
    #[prop(optional, into)] title: Option<String>,
    #[prop(optional, into)] caption: Option<String>,
    #[prop(optional)] header: Option<&'static str>,
    #[prop(optional, into)] label: Option<String>,
    #[prop(optional)] cancel_label: Option<&'static str>,
    /// Extra classes on the panel (a fixed height for search sheets).
    #[prop(optional)] class: &'static str,
    children: Children,
) -> impl IntoView {
    let panel = NodeRef::<leptos::html::Div>::new();
    Effect::new(move || if let Some(el) = panel.get() {
        let target = el.query_selector("[autofocus]").ok().flatten().and_then(|a| a.dyn_into::<web_sys::HtmlElement>().ok());
        match target { Some(t) => { let _ = t.focus(); } None => { let _ = el.focus(); } }
    });
    let esc = window_event_listener(leptos::ev::keydown, move |e| if e.key() == "Escape" { e.stop_propagation(); on_close.run(()) });
    on_cleanup(move || esc.remove());
    let drag = RwSignal::new(0.0f64);
    let start = StoredValue::new(None::<f64>);
    let name = title.clone().or(label);
    let header = header.unwrap_or("close");
    view! {
        <div class="md:hidden fixed inset-0 z-[96] flex flex-col justify-end bg-black/60 animate-[fade-in_.25s_ease-out]"
            on:mousedown=move |ev| if ev.target() == ev.current_target() { on_close.run(()) }>
            <div node_ref=panel role="dialog" aria-modal="true" aria-label=name tabindex="-1"
                style=move || { let d = drag.get(); if d > 0.0 { format!("transform:translateY({d}px)") } else { String::new() } }
                class=format!("w-full max-h-[85dvh] flex flex-col rounded-t-[20px] bg-surface outline-none pb-[max(12px,env(safe-area-inset-bottom))] animate-[sheet-up_.32s_var(--ease-spring)] {class}")>
                <div class="h-5 shrink-0 grid place-items-center touch-none cursor-grab" aria-hidden="true"
                    on:pointerdown=move |e: web_sys::PointerEvent| start.set_value(Some(e.client_y() as f64))
                    on:pointermove=move |e: web_sys::PointerEvent| if let Some(y) = start.get_value() { drag.set((e.client_y() as f64 - y).max(0.0)) }
                    on:pointerup=move |_| { let d = drag.get_untracked(); start.set_value(None); drag.set(0.0); if d > 80.0 { on_close.run(()) } }
                    on:pointercancel=move |_| { start.set_value(None); drag.set(0.0); }>
                    <span class="h-1 w-9 rounded-sm bg-line-strong"></span>
                </div>
                {title.map(|t| match header {
                    "form" => view! {
                        <div class="flex items-center px-2 h-[52px] shrink-0">
                            <button type="button" on:click=move |_| on_close.run(()) class="min-w-[74px] h-11 px-3 text-left text-[15px] font-semibold text-brand-text">"Cancel"</button>
                            <h2 class="flex-1 min-w-0 text-center text-[17px] leading-[1.4] font-semibold truncate">{t}</h2>
                            <span class="min-w-[74px]" aria-hidden="true"></span>
                        </div>
                    }.into_any(),
                    "plain" => view! { <h2 class="px-5 pb-2 text-[17px] leading-[1.4] font-semibold shrink-0">{t}</h2> }.into_any(),
                    _ => view! {
                        <div class="flex items-center gap-2 pl-5 pr-2 min-h-[52px] shrink-0">
                            <div class="flex-1 min-w-0 flex flex-col">
                                <h2 class="text-xl leading-[1.3] font-semibold truncate">{t}</h2>
                                {caption.clone().filter(|c| !c.is_empty()).map(|c| view! { <p class="text-[13px] leading-[1.5] text-muted truncate">{c}</p> })}
                            </div>
                            <button type="button" on:click=move |_| on_close.run(()) aria-label="Close" class="size-11 grid place-items-center rounded-full shrink-0 text-fg" inner_html=svg(X_CIRCLE_FILL, "size-5")></button>
                        </div>
                    }.into_any(),
                })}
                <div class="flex-1 min-h-0 overflow-y-auto overscroll-contain">{children()}</div>
                {cancel_label.map(|l| view! {
                    <div class="px-5 pt-2 pb-2 shrink-0">
                        <button type="button" class=sheet_btn("secondary") on:click=move |_| on_close.run(())>{l}</button>
                    </div>
                })}
            </div>
        </div>
    }
}

/// Sheet/Row: a 48px row (icon tile, label, caption, value, selected check); consecutive rows join into one card.
#[component]
pub(super) fn MRow(
    #[prop(into)] label: String,
    #[prop(optional, into)] icon: Option<String>,
    #[prop(optional, into)] caption: String,
    #[prop(optional, into)] value: String,
    #[prop(optional)] selected: bool,
    #[prop(optional)] destructive: bool,
    #[prop(optional, into)] href: Option<String>,
    #[prop(optional)] on_click: Option<Callback<()>>,
    #[prop(optional)] close: Option<Callback<()>>,
) -> impl IntoView {
    let color = if destructive { "text-delayed" } else { "text-fg" };
    let inner = view! {
        {icon.map(|i| view! { <span class=format!("size-[30px] shrink-0 grid place-items-center rounded-lg bg-hover [&_svg]:size-[18px] {color}") inner_html=i></span> })}
        <span class="flex-1 min-w-0 flex flex-col py-3 text-left">
            <span class=format!("text-[15px] leading-[1.5] {color}")>{label}</span>
            {(!caption.is_empty()).then(|| view! { <span class="text-[13px] leading-[1.5] text-muted">{caption}</span> })}
        </span>
        {(!value.is_empty()).then(|| view! { <span class="text-[13px] leading-[1.5] text-muted text-right max-w-[45%] truncate">{value}</span> })}
        {selected.then(|| view! { <span class="text-brand-text shrink-0" inner_html=svg(CHECK_CIRCLE_FILL, "size-5")></span> })}
    };
    let cls = "sheet-row relative min-h-12 flex items-center gap-3 px-4 active:bg-hover transition-colors";
    match href {
        Some(h) => view! { <a href=h class=cls on:click=move |_| if let Some(c) = close { c.run(()) }>{inner}</a> }.into_any(),
        None => view! {
            <button type="button" class=cls aria-pressed=selected.then_some("true")
                on:click=move |_| { if let Some(c) = close { c.run(()) } if let Some(f) = on_click { f.run(()) } }>{inner}</button>
        }.into_any(),
    }
}

/// Small section heading between rows (Sheet/Row State=Heading).
fn sheet_heading(text: &'static str) -> impl IntoView {
    view! { <p class="px-5 pt-4 pb-2 text-[13px] leading-[1.3] font-semibold text-faint">{text}</p> }
}

// ─── Small pieces ───────────────────────────────────────────────────────────────────────────────────────────────

/// Period navigator (Figma 2550:568): ‹ label ›.
fn period_nav(prev: String, next: String, label: String, class: &'static str) -> impl IntoView {
    let circle = "size-9 rounded-full grid place-items-center bg-ink border border-line-strong";
    view! {
        <div class=format!("flex items-center gap-1 {class}")>
            <a href=prev aria-label="Previous" class="size-11 shrink-0 grid place-items-center"><span class=circle inner_html=icon(lucide::CHEVRON_LEFT, "size-4")></span></a>
            <p class="flex-1 min-w-0 text-center text-[15px] leading-[1.5] font-semibold truncate">{label}</p>
            <a href=next aria-label="Next" class="size-11 shrink-0 grid place-items-center"><span class=circle inner_html=icon(lucide::CHEVRON_RIGHT, "size-4")></span></a>
        </div>
    }
}

/// "Before you submit" row: a green check or an amber warning.
fn check_row(ok: bool, text: String) -> impl IntoView {
    view! {
        <li class="flex items-start gap-2.5 text-[13px] leading-[1.5]">
            {if ok { view! { <span class="contents" inner_html=svg(CHECK_CIRCLE_FILL, "size-4 mt-0.5 shrink-0 text-delivered")></span> } }
             else { view! { <span class="contents" inner_html=svg(WARN_FILL, "size-4 mt-0.5 shrink-0 text-warning")></span> } }}
            <span class=if ok { "text-muted" } else { "text-fg" }>{text}</span>
        </li>
    }
}

/// POST, toast the given text (or the server's "ok" text), then `after` with the response.
fn send(path: String, body: Value, msg: Option<String>, pending: RwSignal<bool>, after: impl FnOnce(Value) + 'static) {
    let t = toasts();
    pending.set(true);
    spawn_local(async move {
        let r = api::post::<Value, _>(&path, &body).await;
        pending.try_set(false);
        match r {
            Ok(v) => {
                if let Some(m) = msg.or_else(|| v["ok"].as_str().map(str::to_string)) { t.success(m); }
                after(v);
            }
            Err(e) if e.signed_out() => {}
            Err(e) => t.error(e.error),
        }
    });
}

// ─── Task picker (Start a timer / Switch task / Fill gap / Move to task / Add a row) ────────────────────────────

/// Search + "Assigned to you" first, then everything else. Tapping a task picks it.
#[component]
fn TaskSearch(tasks: StoredValue<Vec<TaskOpt>>, pick: Callback<TaskOpt>, #[prop(optional)] selected: Option<String>, #[prop(optional)] compact: bool) -> impl IntoView {
    let q = RwSignal::new(String::new());
    let lists = Memo::new(move |_| {
        let s = q.get().trim().to_lowercase();
        let n = if compact { 6 } else { 30 };
        tasks.with_value(|ts| {
            let f: Vec<&TaskOpt> = ts.iter().filter(|t| s.is_empty() || format!("{} {}", t.title, t.board).to_lowercase().contains(&s)).collect();
            let mine: Vec<TaskOpt> = f.iter().filter(|t| t.mine).take(n).map(|t| (*t).clone()).collect();
            let rest: Vec<TaskOpt> = f.iter().filter(|t| !t.mine).take(n).map(|t| (*t).clone()).collect();
            (mine, rest)
        })
    });
    let selected = StoredValue::new(selected);
    let row = move |t: TaskOpt| {
        let on = selected.with_value(|s| s.as_deref() == Some(t.id.as_str()));
        let t2 = t.clone();
        view! {
            <li>
                <button type="button" aria-pressed=on.to_string() on:click=move |_| pick.run(t2.clone())
                    class=if on { "w-full min-h-[52px] px-5 py-2.5 flex items-center gap-3 text-left active:bg-surface-2 bg-brand-subtle" } else { "w-full min-h-[52px] px-5 py-2.5 flex items-center gap-3 text-left active:bg-surface-2" }>
                    <span aria-hidden="true" class="size-2.5 rounded-[3px] shrink-0" style=format!("background:{}", t.color)></span>
                    <span class="flex-1 min-w-0 flex flex-col">
                        <span class="text-[15px] leading-[1.5] truncate">{t.title.clone()}</span>
                        <span class="text-[13px] leading-[1.5] text-muted truncate">{t.board.clone()}</span>
                    </span>
                    {on.then(|| view! { <span aria-hidden="true" class="size-2 rounded-full bg-brand shrink-0"></span> })}
                </button>
            </li>
        }
    };
    view! {
        <div class="flex flex-col pb-2">
            <label class="relative block mx-5 mb-2">
                <span class="sr-only">"Search tasks"</span>
                <span class="absolute left-4 top-1/2 -translate-y-1/2 text-faint" inner_html=icon(lucide::SEARCH, "size-5")></span>
                <input prop:value=move || q.get() on:input=move |e| q.set(event_target_value(&e)) placeholder="Search tasks" type="search" enterkeyhint="search"
                    class="w-full h-12 rounded-full bg-surface-2 border border-hover pl-12 pr-11 text-base text-fg placeholder:text-faint outline-none focus:border-focus" />
                {move || (!q.get().is_empty()).then(|| view! {
                    <button type="button" aria-label="Clear search" on:click=move |_| q.set(String::new()) class="absolute right-0 top-0 size-12 grid place-items-center text-fg" inner_html=svg(X_CIRCLE_FILL, "size-5")></button>
                })}
            </label>
            {move || {
                let (mine, rest) = lists.get();
                let empty = mine.is_empty() && rest.is_empty();
                let has_mine = !mine.is_empty();
                view! {
                    {has_mine.then(|| view! { {sheet_heading("Assigned to you")}<ul>{mine.into_iter().map(row).collect_view()}</ul> })}
                    {(!rest.is_empty()).then(|| view! { {sheet_heading(if has_mine { "Other tasks" } else { "Tasks" })}<ul>{rest.into_iter().map(row).collect_view()}</ul> })}
                    {empty.then(|| view! { <p class="px-5 py-4 text-[15px] text-muted">{format!("No tasks match “{}”.", q.get_untracked())}</p> })}
                }
            }}
        </div>
    }
}

#[component]
fn TaskPickerSheet(
    #[prop(into)] title: String,
    #[prop(optional, into)] caption: Option<String>,
    tasks: Vec<TaskOpt>,
    #[prop(optional)] selected: Option<String>,
    pick: Callback<TaskOpt>,
    close: Callback<()>,
) -> impl IntoView {
    let tasks = StoredValue::new(tasks);
    let pick = Callback::new(move |t: TaskOpt| { close.run(()); pick.run(t); });
    match caption {
        Some(c) => view! {
            <MSheet on_close=close title=title caption=c cancel_label="Cancel" class="h-[85dvh]">
                <TaskSearch tasks=tasks pick=pick selected=selected.unwrap_or_default() />
            </MSheet>
        }.into_any(),
        None => view! {
            <MSheet on_close=close title=title cancel_label="Cancel" class="h-[85dvh]">
                <TaskSearch tasks=tasks pick=pick selected=selected.unwrap_or_default() />
            </MSheet>
        }.into_any(),
    }
}

// ─── Sheet – Add time (2580:16961) ──────────────────────────────────────────────────────────────────────────────

#[derive(Clone, PartialEq)]
struct AddPreset {
    day: String,
    from: String,
    to: String,
    task: Option<String>,
}
impl AddPreset {
    fn day(day: &str) -> Self { Self { day: day.into(), from: "09:00".into(), to: "10:00".into(), task: None } }
}

/// Pick a task, the day and the span you worked, then Add. Logs an exact-time entry.
#[component]
fn AddTimeSheet(tasks: Vec<TaskOpt>, preset: AddPreset, close: Callback<()>, done: Callback<()>) -> impl IntoView {
    let task = RwSignal::new(preset.task.as_ref().and_then(|id| tasks.iter().find(|t| &t.id == id).cloned()));
    let tasks = StoredValue::new(tasks);
    let date = RwSignal::new(preset.day);
    let from = RwSignal::new(preset.from);
    let to = RwSignal::new(preset.to);
    let note = RwSignal::new(String::new());
    let pending = RwSignal::new(false);
    let at = move |hhmm: String| format!("{}T{hhmm}", date.get());
    let sec = move || {
        if date.get().is_empty() || from.get().is_empty() || to.get().is_empty() { return 0; }
        ((ui::ms(&at(to.get())) - ui::ms(&at(from.get()))) / 1000.0) as i64
    };
    let submit = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        let Some(t) = task.get_untracked() else { return };
        if sec() <= 0 { return; }
        let n = note.get_untracked();
        let mut body = json!({ "taskId": t.id, "start": ui::local_to_iso(&at(from.get_untracked())), "end": ui::local_to_iso(&at(to.get_untracked())) });
        if !n.trim().is_empty() { body["note"] = json!(n); }
        send("/api/time/log".into(), body, Some("Time added".into()), pending, move |_| { close.run(()); done.run(()); });
    };
    view! {
        <MSheet on_close=close title="Add time" header="form" class="h-[92dvh] max-h-[92dvh]">
            <form on:submit=submit class="flex flex-col gap-4 pb-2">
                {move || match task.get() {
                    Some(t) => view! {
                        <div class="mx-5 rounded-xl bg-brand-subtle border border-selected px-4 py-3 flex items-center gap-3">
                            <span class="text-brand-text shrink-0" inner_html=svg(CHECK_CIRCLE_FILL, "size-5")></span>
                            <span class="flex-1 min-w-0">
                                <span class="block text-[15px] leading-[1.5] font-semibold truncate">{t.title.clone()}</span>
                                <span class="block text-[13px] leading-[1.5] text-muted truncate">{t.board.clone()}</span>
                            </span>
                            <button type="button" on:click=move |_| task.set(None) class="min-h-11 px-2 text-[13px] font-semibold text-brand-text">"Change"</button>
                        </div>
                    }.into_any(),
                    None => view! { <TaskSearch tasks=tasks pick=Callback::new(move |t| task.set(Some(t))) compact=true /> }.into_any(),
                }}
                <div class="px-5 flex flex-col gap-4">
                    <label class="flex flex-col gap-2"><span class=M_LABEL>"Date"</span>
                        <input type="date" required=true prop:value=move || date.get() on:input=move |e| date.set(event_target_value(&e)) class=M_FIELD /></label>
                    <div class="grid grid-cols-2 gap-3">
                        <label class="flex flex-col gap-2"><span class=M_LABEL>"From"</span>
                            <input type="time" required=true prop:value=move || from.get() on:input=move |e| from.set(event_target_value(&e)) class=M_FIELD /></label>
                        <label class="flex flex-col gap-2"><span class=M_LABEL>"To"</span>
                            <input type="time" required=true prop:value=move || to.get() on:input=move |e| to.set(event_target_value(&e)) class=M_FIELD /></label>
                    </div>
                    {move || if sec() > 0 {
                        view! { <p class="text-[15px] leading-[1.3] font-semibold text-brand-text tabular-nums -mt-1">{hm(sec())}</p> }.into_any()
                    } else {
                        view! { <p role="alert" class="text-[13px] text-delayed -mt-1">"The end must be after the start."</p> }.into_any()
                    }}
                    <label class="flex flex-col gap-2"><span class=M_LABEL>"Note"</span>
                        <input maxlength="500" prop:value=move || note.get() on:input=move |e| note.set(event_target_value(&e)) placeholder="What did you work on?" class=M_FIELD /></label>
                    <button class=format!("{} mt-1", sheet_btn("primary")) disabled=move || pending.get() || task.with(|t| t.is_none()) || sec() <= 0>
                        {move || if task.with(|t| t.is_some()) { "Add" } else { "Choose a task" }}
                    </button>
                </div>
            </form>
        </MSheet>
    }
}

// ─── Track — Edit entry (2582:17045), pushed from Track and Calendar ────────────────────────────────────────────

/// Back arrow, "Edit entry", the day and task as caption, ⋯ menu with Delete; Task, Note, Start/End, Duration,
/// Billable and a pinned "Save changes" button.
#[component]
fn EntryEditor(entry: Entry, tasks: Vec<TaskOpt>, #[prop(into)] back: String, done: Callback<()>) -> impl IntoView {
    let task_id = RwSignal::new(entry.task.as_ref().map(|t| t.id.clone()).unwrap_or_default());
    let note = RwSignal::new(entry.note.clone().unwrap_or_default());
    let from = RwSignal::new(ui::hh_mm(&entry.start));
    let to = RwSignal::new(entry.end.as_deref().map(ui::hh_mm).unwrap_or_default());
    let billable = RwSignal::new(entry.billable);
    let picking = RwSignal::new(false);
    let menu = RwSignal::new(false);
    let confirm = RwSignal::new(false);
    let pending = RwSignal::new(false);
    let tasks = StoredValue::new(tasks);
    let ended = entry.end.is_some();
    let start_iso = entry.start.clone();
    let start_sv = StoredValue::new(entry.start.clone());
    let entry_sec = entry.sec;
    let sec = move || if ended { start_sv.with_value(|s| ((ui::ms(&with_time(s, &to.get())) - ui::ms(&with_time(s, &from.get()))) / 1000.0) as i64) } else { entry_sec };
    let one_task = entry.task.clone();
    let task_title = move || {
        let id = task_id.get();
        tasks.with_value(|ts| ts.iter().find(|t| t.id == id).map(|t| t.title.clone()))
            .or_else(|| one_task.as_ref().filter(|t| t.id == id).and_then(|t| t.title.clone()))
    };
    let d = ui::date(&entry.start);
    let day = format!("{} {} {}", ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][d.get_day() as usize % 7], d.get_date(), ui::MONTHS[d.get_month() as usize]);
    use_pushed_bar(PushedBar {
        title: "Edit entry".into(),
        caption: Some(format!("{day} · {}", entry.task.as_ref().and_then(|t| t.title.clone()).unwrap_or_else(|| "No task".into()))),
        back: back.clone(),
        action: Some(("More".into(), ELLIPSIS_FILL.into(), Callback::new(move |_| menu.set(true)))),
        hide_tab_bar: true,
    });
    let navigate = StoredValue::new_local(use_navigate());
    let back = StoredValue::new(back);
    let leave = move || { done.run(()); navigate.with_value(|n| n(&back.get_value(), Default::default())); };
    let id = StoredValue::new(entry.id.clone());
    let save = move |_| {
        let mut body = json!({ "note": note.get_untracked(), "billable": billable.get_untracked() });
        let tid = task_id.get_untracked();
        if !tid.is_empty() { body["taskId"] = json!(tid); }
        if ended {
            body["start"] = json!(with_time(&start_iso, &from.get_untracked()));
            body["end"] = json!(with_time(&start_iso, &to.get_untracked()));
        }
        send(format!("/api/time/entries/{}", id.get_value()), body, Some("Entry updated".into()), pending, move |_| leave());
    };
    view! {
        <div class="md:hidden min-h-full flex flex-col">
            <div class="flex-1 flex flex-col gap-5 px-4 pt-4 pb-28">
                <div class="flex flex-col gap-2">
                    <span class=M_LABEL>"Task"</span>
                    <button type="button" on:click=move |_| picking.set(true) class=format!("{M_FIELD} flex items-center gap-3 text-left")>
                        <span class="flex-1 min-w-0 truncate">{move || match task_title() { Some(t) => view! { <span>{t}</span> }.into_any(), None => view! { <span class="text-faint">"Choose a task…"</span> }.into_any() }}</span>
                        <span class="text-muted shrink-0" inner_html=icon(lucide::CHEVRON_DOWN, "size-5")></span>
                    </button>
                </div>
                <label class="flex flex-col gap-2"><span class=M_LABEL>"Note"</span>
                    <input maxlength="500" prop:value=move || note.get() on:input=move |e| note.set(event_target_value(&e)) placeholder="What did you work on?" class=M_FIELD /></label>
                {if ended {
                    view! {
                        <div class="grid grid-cols-2 gap-3">
                            <label class="flex flex-col gap-2"><span class=M_LABEL>"Start"</span>
                                <input type="time" prop:value=move || from.get() on:input=move |e| from.set(event_target_value(&e)) class=M_FIELD /></label>
                            <label class="flex flex-col gap-2"><span class=M_LABEL>"End"</span>
                                <input type="time" prop:value=move || to.get() on:input=move |e| to.set(event_target_value(&e)) class=M_FIELD /></label>
                        </div>
                    }.into_any()
                } else {
                    view! { <p class="text-[13px] leading-[1.5] text-muted">"The timer is still running. Stop it to change its start and end."</p> }.into_any()
                }}
                <div class="flex items-center justify-between min-h-11 text-[15px] leading-[1.5]">
                    <span class="text-muted">"Duration"</span>
                    <span class=move || if sec() <= 0 { "tabular-nums text-delayed" } else { "tabular-nums" }>{move || if sec() > 0 { hm(sec()) } else { "End before start".into() }}</span>
                </div>
                <div class="flex items-center gap-3">
                    <span class="flex-1">
                        <span class="block text-[15px] leading-[1.5]">"Billable"</span>
                        <span class="block text-[13px] leading-[1.5] text-muted">{move || if billable.get() { "Counts towards client invoices" } else { "Not billed to the client" }}</span>
                    </span>
                    <button type="button" role="switch" aria-checked=move || billable.get().to_string() aria-label="Billable" on:click=move |_| billable.update(|b| *b = !*b)
                        class="h-11 w-[60px] shrink-0 grid place-items-center">
                        <span class=move || if billable.get() { "relative h-[31px] w-[51px] rounded-full transition-colors bg-brand" } else { "relative h-[31px] w-[51px] rounded-full transition-colors bg-line-strong" }>
                            <span class=move || if billable.get() { "absolute top-0.5 size-[27px] rounded-full bg-white shadow transition-[left] left-[22px]" } else { "absolute top-0.5 size-[27px] rounded-full bg-white shadow transition-[left] left-0.5" }></span>
                        </span>
                    </button>
                </div>
                <p class="text-[13px] leading-[1.5] text-muted">"Delete is in the ⋯ menu."</p>
            </div>
            <div class="md:hidden fixed inset-x-0 bottom-0 z-40 bg-ink border-t border-line px-4 pt-3 pb-[max(12px,env(safe-area-inset-bottom))]">
                <button type="button" on:click=save disabled=move || pending.get() || (ended && sec() <= 0) || task_id.with(|t| t.is_empty()) class=sheet_btn("primary")>
                    {move || if pending.get() { "Saving…" } else { "Save changes" }}
                </button>
            </div>
            <Show when=move || picking.get()>
                <TaskPickerSheet title="Choose a task" tasks=tasks.get_value() selected=task_id.get_untracked()
                    pick=Callback::new(move |t: TaskOpt| task_id.set(t.id)) close=Callback::new(move |_| picking.set(false)) />
            </Show>
            <Show when=move || menu.get()>
                {
                    let close = Callback::new(move |_| menu.set(false));
                    view! {
                        <MSheet on_close=close title="Entry" header="plain" cancel_label="Cancel">
                            <MRow label="Delete entry" icon=ui::fill(crate::fill::TRASH, "") destructive=true close=close on_click=Callback::new(move |_| confirm.set(true)) />
                        </MSheet>
                    }
                }
            </Show>
            <Show when=move || confirm.get()>
                <ConfirmSheet title="Delete this entry?" body="This can’t be undone." confirm_label="Delete" danger=true
                    on_confirm=Callback::new(move |_| { confirm.set(false); send("/api/time/bulk".into(), json!({ "ids": [id.get_value()], "op": "delete" }), Some("Entry deleted".into()), pending, move |_| leave()); })
                    on_cancel=Callback::new(move |_| confirm.set(false)) />
            </Show>
        </div>
    }
}
