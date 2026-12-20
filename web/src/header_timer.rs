//! The running timer in the desktop header (components/shell/RunningTimer.tsx): while a timer runs, a pill with the
//! task (links to it), the live elapsed time and Stop; past 8 hours it turns tangerine and Stop first asks when work
//! actually stopped. With no timer, "Resume: <last task>" restarts the last one. The browser tab shows the time too.
use crate::{api, mobile_shell, ui};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use serde_json::{json, Value};
use std::cell::RefCell;

/// Past 8 hours a timer counts as forgotten (LONG_RUNNING_SEC).
const LONG_RUNNING_SEC: i64 = 8 * 3600;
const PLAY: &str = r#"<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true" class="size-3 ml-0.5"><path d="M7 4.5v15a1 1 0 0 0 1.5.86l12.5-7.5a1 1 0 0 0 0-1.72L8.5 3.64A1 1 0 0 0 7 4.5"/></svg>"#;
const SQUARE: &str = r#"<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true" class="size-3"><rect x="4" y="4" width="16" height="16" rx="2"/></svg>"#;
const TIMER: &str = r#"<line x1="10" x2="14" y1="2" y2="2"/><line x1="12" x2="15" y1="14" y2="11"/><circle cx="12" cy="14" r="8"/>"#;
const TRIANGLE: &str = r#"<path d="m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3"/><path d="M12 9v4"/><path d="M12 17h.01"/>"#;

thread_local! {
    /// The page's own title while the tab shows "▶ 0:12:03 · Task · <title>".
    static BASE_TITLE: RefCell<Option<String>> = const { RefCell::new(None) };
}

fn now_s() -> f64 { js_sys::Date::now() / 1000.0 }

#[component]
pub fn HeaderTimer() -> impl IntoView {
    let data = RwSignal::new(Value::Null);
    let load = move || {
        spawn_local(async move {
            if let Ok(v) = api::get::<Value>("/api/mobile/shell").await { data.try_set(v); }
        })
    };
    load();
    let ev = window_event_listener(leptos::ev::Custom::<web_sys::Event>::new("omx:timer"), move |_| load());
    on_cleanup(move || ev.remove());
    // Timers started elsewhere (another tab, the phone, the API): re-read when the tab comes back and every 30 s.
    let focus = window_event_listener(leptos::ev::focus, move |_| load());
    on_cleanup(move || focus.remove());
    if let Ok(h) = set_interval_with_handle(load, std::time::Duration::from_secs(30)) { on_cleanup(move || h.clear()); }

    move || {
        let d = data.get();
        if !d["running"].is_null() {
            view! { <Running running=d["running"].clone() /> }.into_any()
        } else if let (Some(id), Some(title)) = (d["lastTask"]["id"].as_str(), d["lastTask"]["title"].as_str()) {
            view! { <Resume id=id.to_string() title=title.to_string() /> }.into_any()
        } else if d.is_null() {
            ().into_any()
        } else {
            view! {
                <span class="hidden sm:inline-flex items-center gap-2 text-xs text-muted whitespace-nowrap">
                    <span inner_html=ui::lucide(TIMER, "size-4")></span>"No timer running"
                </span>
            }.into_any()
        }
    }
}

#[component]
fn Resume(id: String, title: String) -> impl IntoView {
    let toasts = ui::toasts();
    let pending = RwSignal::new(false);
    let tip = format!("Resume timer on “{title}”");
    let start = move |_| {
        let id = id.clone();
        pending.set(true);
        spawn_local(async move {
            match api::post::<Value, _>(&format!("/api/tasks/{id}/timer/start"), &json!({})).await {
                Ok(_) => {}
                Err(e) if e.signed_out() => {}
                Err(e) => toasts.error(e.error),
            }
            pending.try_set(false);
        });
    };
    view! {
        <button type="button" on:click=start disabled=move || pending.get() title=tip.clone() aria-label=tip.clone()
            class="flex items-center gap-2 hit-44 rounded-full bg-surface-2 hover:bg-hover pl-3 pr-1 py-0.5 text-xs text-muted hover:text-fg max-w-[18rem] disabled:opacity-60">
            <span class="truncate"><span class="hidden sm:inline">"Resume: "</span>{title}</span>
            <span class="size-7 rounded-full bg-brand text-white grid place-items-center shrink-0" inner_html=PLAY></span>
        </button>
    }
}

#[component]
fn Running(running: Value) -> impl IntoView {
    let toasts = ui::toasts();
    let started = ui::ms(running["startedAt"].as_str().unwrap_or_default()) / 1000.0;
    let now = RwSignal::new(now_s());
    if let Ok(h) = set_interval_with_handle(move || { now.try_set(now_s()); }, std::time::Duration::from_secs(1)) { on_cleanup(move || h.clear()); }
    let elapsed = move || (now.get() - started).max(0.0) as i64;
    let long = move || elapsed() > LONG_RUNNING_SEC;
    let title = running["task"]["title"].as_str().unwrap_or("Untitled").to_string();
    let href = match (running["task"]["boardId"].as_str(), running["task"]["id"].as_str()) {
        (Some(b), Some(t)) => format!("/boards/{b}?task={t}"),
        _ => "/timesheet".to_string(),
    };

    // Keep the running time in the browser tab title, like Toggl.
    let tab_task = running["task"]["title"].as_str().unwrap_or("Timer").to_string();
    Effect::new(move |_| {
        let t = ui::fmt_duration(elapsed(), true);
        let doc = document();
        let cur = doc.title();
        BASE_TITLE.with(|b| {
            let mut b = b.borrow_mut();
            if b.is_none() || !cur.starts_with('▶') { *b = Some(cur); }
            doc.set_title(&format!("▶ {t} · {tab_task} · {}", b.as_deref().unwrap_or_default()));
        });
    });
    on_cleanup(|| BASE_TITLE.with(|b| if let Some(t) = b.borrow_mut().take() { document().set_title(&t) }));

    let ask = RwSignal::new(false);
    let stop = move |_| if long() { ask.set(true) } else { mobile_shell::stop_timer(None, elapsed(), toasts) };
    view! {
        <div class=move || format!("flex items-center gap-2 rounded-full pl-3 pr-1 py-0.5 max-w-[20rem] sm:max-w-none {}", if long() { "bg-warning-bg" } else { "bg-brand-subtle" })
            title=move || long().then_some("This timer has been running for over 8 hours")>
            {move || if long() {
                view! { <span class="text-warning shrink-0" inner_html=ui::lucide(TRIANGLE, "size-4")></span> }.into_any()
            } else {
                view! { <span class="size-2 rounded-full bg-brand-soft animate-pulse shrink-0" aria-hidden="true"></span> }.into_any()
            }}
            <A href=href attr:class="hidden sm:block text-xs leading-[1.5] text-muted max-w-60 truncate hover:text-fg">{title}</A>
            <span class=move || format!("text-sm font-semibold tabular-nums {}", if long() { "text-warning" } else { "text-brand-text" }) aria-live="off">
                {move || ui::fmt_duration(elapsed(), true)}
            </span>
            <button type="button" on:click=stop aria-label="Stop timer" title="Stop timer"
                class="hit-44 size-7 rounded-full bg-brand text-white grid place-items-center hover:bg-brand-600 shrink-0" inner_html=SQUARE></button>
        </div>
        <Show when=move || ask.get()>
            {move || {
                let hhmm = { let d = js_sys::Date::new_0(); format!("{:02}:{:02}", d.get_hours(), d.get_minutes()) };
                view! {
                    <ui::Prompt title="Did you forget to stop the timer?"
                        body=format!("It has been running for {}. When did you actually stop working? (24-hour time today, or leave as now)", ui::fmt_duration(elapsed(), false))
                        value=hhmm placeholder="HH:MM" confirm_label="Stop timer" required=false
                        on_confirm=Callback::new(move |v: String| { ask.set(false); mobile_shell::stop_timer(mobile_shell::today_at(&v), elapsed(), toasts) })
                        on_cancel=Callback::new(move |_| ask.set(false)) />
                }
            }}
        </Show>
    }
}
