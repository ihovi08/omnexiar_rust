//! Ask Omnexiar (components/shell/AskPanel.tsx): the header "✦ Ask" pill and the right-hand panel. Answers about the
//! person's own workspace; proposed changes come back as cards that only run on Confirm. Renders nothing unless
//! GET /api/ask says the assistant is available (or, for the owner, that it still needs setting up).
use crate::{api, icons, Me};
use wasm_bindgen::{closure::Closure, JsCast, JsValue};
use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use serde::Deserialize;
use serde_json::{json, Value};

const X: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="size-4"><path d="M18 6 6 18"></path><path d="m6 6 12 12"></path></svg>"##;
const SHIELD: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="size-3.5 shrink-0 mt-0.5"><path d="M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1z"></path><path d="m9 12 2 2 4-4"></path></svg>"##;
const SHIELD_BTN: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="size-5" aria-hidden="true"><path d="M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1z"></path><path d="m9 12 2 2 4-4"></path></svg>"##;
const MIC: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="size-5" aria-hidden="true"><path d="M12 19v3"></path><path d="M19 10v2a7 7 0 0 1-14 0v-2"></path><rect x="9" y="2" width="6" height="13" rx="3"></rect></svg>"##;
const ARROW_UP: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.25" stroke-linecap="round" stroke-linejoin="round" class="size-5" aria-hidden="true"><path d="m5 12 7-7 7 7"></path><path d="M12 19V5"></path></svg>"##;
const NEW_CHAT: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="size-[18px]" aria-hidden="true"><path d="M12 3H5a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2v-7"></path><path d="M18.375 2.625a1 1 0 0 1 3 3l-9.013 9.014a2 2 0 0 1-.853.505l-2.873.84a.5.5 0 0 1-.62-.62l.84-2.873a2 2 0 0 1 .506-.852z"></path></svg>"##;
const EXPAND: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="size-4" aria-hidden="true"><path d="M15 3h6v6"></path><path d="m21 3-7 7"></path><path d="m3 21 7-7"></path><path d="M9 21H3v-6"></path></svg>"##;
const SHRINK: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="size-4" aria-hidden="true"><path d="m14 10 7-7"></path><path d="M20 10h-6V4"></path><path d="m3 21 7-7"></path><path d="M4 14h6v6"></path></svg>"##;
const PILL: &str = "hit-44 flex items-center justify-center gap-1.5 h-[35px] w-[35px] md:w-auto rounded-full border border-focus md:px-3.5 text-sm font-medium text-brand-text hover:bg-brand-subtle";

#[derive(Clone, Debug, Default, Deserialize)]
struct Availability {
    #[serde(default)]
    enabled: bool,
    setup: Option<String>,
    #[serde(default)]
    suggestions: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
struct Line {
    label: String,
    value: String,
}

#[derive(Clone, Debug, Deserialize)]
struct Proposal {
    id: String,
    title: String,
    #[serde(default)]
    lines: Vec<Line>,
    #[serde(default)]
    warnings: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum PState {
    Pending,
    Running,
    Done,
    Failed,
    Cancelled,
}

#[derive(Clone)]
struct Card {
    p: Proposal,
    state: RwSignal<PState>,
    message: RwSignal<String>,
    href: RwSignal<Option<String>>,
}

#[derive(Clone)]
struct Turn {
    user: bool,
    text: String,
    error: bool,
    cards: Vec<Card>,
}

/// The panel's state lives outside the page shell (which is rebuilt on every route), so the conversation and the open
/// panel survive moving around the app, as in Next where the header is part of the layout.
#[derive(Clone, Copy)]
struct Store {
    avail: RwSignal<Option<Availability>>,
    open: RwSignal<bool>,
    turns: RwSignal<Vec<Turn>>,
    q: RwSignal<String>,
    busy: RwSignal<bool>,
}

thread_local! {
    static STORE: std::cell::OnceCell<(Owner, Store)> = const { std::cell::OnceCell::new() };
}

fn with_store<T>(f: impl FnOnce(&Owner, Store) -> T) -> T {
    STORE.with(|s| {
        let (o, st) = s.get_or_init(|| {
            // new_root makes itself the current owner; put the caller's back so its views keep their context (Router).
            let prev = Owner::current();
            let o = Owner::new_root(None);
            if let Some(p) = prev {
                p.set();
            }
            let st = o.with(|| Store { avail: RwSignal::new(None), open: RwSignal::new(false), turns: RwSignal::new(Vec::new()), q: RwSignal::new(String::new()), busy: RwSignal::new(false) });
            (o, st)
        });
        f(o, *st)
    })
}

fn store() -> Store {
    with_store(|_, st| st)
}

/// Text-only history for the server: decided proposals are appended so the model knows what happened.
fn history_text(t: &Turn) -> String {
    let notes: Vec<String> = t
        .cards
        .iter()
        .filter_map(|c| match c.state.get_untracked() {
            PState::Done => Some(format!("(The person confirmed: {}.)", c.p.title)),
            PState::Cancelled => Some(format!("(The person cancelled: {}.)", c.p.title)),
            _ => None,
        })
        .collect();
    if notes.is_empty() { t.text.clone() } else { format!("{}\n\n{}", t.text, notes.join("\n")) }
}

/// Only same-app relative paths become links.
fn in_app(href: &str) -> bool {
    href.starts_with('/') && !href.starts_with("//") && !href.contains('\\')
}

enum Piece {
    Text(String),
    Link(String, String),
    Bold(String),
}

/// Plain text with markdown links to in-app paths ([title](/boards/…)) and **bold**. Nothing else is interpreted.
fn pieces(text: &str) -> Vec<Piece> {
    let c: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut buf = String::new();
    let mut i = 0;
    let flush = |buf: &mut String, out: &mut Vec<Piece>| {
        if !buf.is_empty() {
            out.push(Piece::Text(std::mem::take(buf)));
        }
    };
    while i < c.len() {
        if c[i] == '[' {
            // [label](href): label 1–200 chars without ] or newline, href 1–300 chars without ) or whitespace.
            let mut j = i + 1;
            while j < c.len() && c[j] != ']' && c[j] != '\n' && j - i <= 201 {
                j += 1;
            }
            if j < c.len() && c[j] == ']' && j > i + 1 && j - i - 1 <= 200 && c.get(j + 1) == Some(&'(') {
                let mut k = j + 2;
                while k < c.len() && c[k] != ')' && !c[k].is_whitespace() && k - j - 2 <= 300 {
                    k += 1;
                }
                if k < c.len() && c[k] == ')' && k > j + 2 && k - j - 2 <= 300 {
                    flush(&mut buf, &mut out);
                    out.push(Piece::Link(c[i + 1..j].iter().collect(), c[j + 2..k].iter().collect()));
                    i = k + 1;
                    continue;
                }
            }
        }
        if c[i] == '*' && c.get(i + 1) == Some(&'*') {
            let mut j = i + 2;
            while j < c.len() && c[j] != '*' && c[j] != '\n' && j - i - 2 <= 200 {
                j += 1;
            }
            if j + 1 < c.len() && c[j] == '*' && c[j + 1] == '*' && j > i + 2 && j - i - 2 <= 200 {
                flush(&mut buf, &mut out);
                out.push(Piece::Bold(c[i + 2..j].iter().collect()));
                i = j + 2;
                continue;
            }
        }
        buf.push(c[i]);
        i += 1;
    }
    flush(&mut buf, &mut out);
    out
}

fn rich(text: &str) -> impl IntoView {
    pieces(text)
        .into_iter()
        .map(|p| match p {
            Piece::Text(t) => t.into_any(),
            Piece::Link(label, href) if in_app(&href) => view! {
                <A href=href attr:class="text-brand-text underline underline-offset-2 hover:no-underline">{label}</A>
            }
            .into_any(),
            Piece::Link(label, _) => label.into_any(),
            Piece::Bold(b) => view! { <strong class="font-semibold">{b}</strong> }.into_any(),
        })
        .collect_view()
}

/// Header entry point: the "✦ Ask" pill plus the panel.
#[component]
pub fn AskPanel() -> impl IntoView {
    let Store { avail, open, q, .. } = store();
    // openAsk(question) from the command palette: open the panel with the question filled in (AskPanel.tsx).
    let opener = window_event_listener_untyped("fd:open-ask", move |e| {
        let question = js_sys::Reflect::get(&e, &"detail".into()).ok()
            .and_then(|d| js_sys::Reflect::get(&d, &"question".into()).ok())
            .and_then(|v| v.as_string());
        if let Some(text) = question.filter(|t| !t.is_empty()) { q.try_set(text); }
        open.try_set(true);
    });
    on_cleanup(move || opener.remove());
    // Asked once per page load (ask-availability.ts).
    if avail.get_untracked().is_none() {
        spawn_local(async move {
            if let Ok(a) = api::get::<Availability>("/api/ask").await {
                avail.set(Some(a));
            }
        });
    }
    let pill_ref = NodeRef::<html::Button>::new();
    let phone = crate::mobile_shell::use_phone();
    move || {
        let a = avail.get()?;
        if !a.enabled {
            // Owner, assistant not usable yet: the button goes to the setup page.
            let setup = a.setup?;
            let why = if setup == "off" { "Ask Omnexiar is switched off. Turn it on" } else { "Add an Anthropic API key to turn on Ask Omnexiar" };
            return Some(
                view! {
                    <A href="/settings/integrations" attr:title=format!("{why} in Settings → Integrations & API keys") attr:aria-label="Set up Ask Omnexiar" attr:class=PILL>
                        <span class="contents" inner_html=icons::ASK></span><span class="hidden md:inline">"Ask"</span>
                    </A>
                }
                .into_any(),
            );
        }
        let suggestions = a.suggestions.clone();
        Some(
            view! {
                <button node_ref=pill_ref title="Ask Omnexiar" aria-label="Ask Omnexiar" class=PILL on:click=move |_| open.set(true)>
                    <span class="contents" inner_html=icons::ASK></span><span class="hidden md:inline">"Ask"</span>
                </button>
                // Phones open the panel from the phone top bar instead (AskPhoneButton).
                <Show when=move || open.get() && !phone.get()>
                    <Drawer suggestions=suggestions.clone() open=open pill=pill_ref />
                </Show>
            }
            .into_any(),
        )
    }
}

/// The phone top bar's Ask button (mobile_shell.rs): the same panel, full screen.
#[component]
pub fn AskPhoneButton() -> impl IntoView {
    let Store { avail, open, .. } = store();
    let btn = NodeRef::<html::Button>::new();
    move || {
        let a = avail.get().filter(|a| a.enabled)?;
        let suggestions = a.suggestions.clone();
        Some(view! {
            <button node_ref=btn type="button" aria-label="Ask Omnexiar" title="Ask Omnexiar"
                class="group relative size-11 shrink-0 grid place-items-center text-brand-text" on:click=move |_| open.set(true)>
                <span class="size-9 grid place-items-center rounded-full group-active:bg-surface-2 [&_svg]:size-5" inner_html=icons::ASK></span>
            </button>
            <Show when=move || open.get()>
                <Drawer suggestions=suggestions.clone() open=open pill=btn />
            </Show>
        })
    }
}

#[component]
fn Drawer(suggestions: Vec<String>, open: RwSignal<bool>, pill: NodeRef<html::Button>) -> impl IntoView {
    let Store { turns, q, busy, .. } = store();
    let input_ref = NodeRef::<html::Textarea>::new();
    let list_ref = NodeRef::<html::Div>::new();
    let has_suggestions = !suggestions.is_empty();

    let close = move || {
        open.set(false);
        if let Some(b) = pill.get_untracked() {
            let _ = b.focus();
        }
    };
    Effect::new(move |_| {
        if let Some(i) = input_ref.get() {
            let _ = i.focus();
        }
    });
    let esc = window_event_listener(leptos::ev::keydown, move |e| {
        let modal = document().query_selector("[aria-modal=true]").ok().flatten().is_some();
        if e.key() == "Escape" && !modal {
            close();
        }
    });
    on_cleanup(move || esc.remove());
    // Keep the newest turn in view.
    Effect::new(move |_| {
        turns.track();
        busy.track();
        if let Some(l) = list_ref.get() {
            l.set_scroll_top(l.scroll_height());
        }
    });

    let ask = move |question: String| {
        let text = question.trim().to_string();
        if text.is_empty() || busy.get_untracked() {
            return;
        }
        let history: Vec<Value> = {
            let ts = turns.get_untracked();
            let ok: Vec<&Turn> = ts.iter().filter(|t| !t.error).collect();
            ok[ok.len().saturating_sub(12)..].iter().map(|t| json!({ "role": if t.user { "user" } else { "assistant" }, "text": history_text(t) })).collect()
        };
        turns.update(|ts| ts.push(Turn { user: true, text: text.clone(), error: false, cards: vec![] }));
        q.set(String::new());
        busy.set(true);
        spawn_local(async move {
            let turn = match api::post::<Value, _>("/api/ask", &json!({ "question": text, "history": history })).await {
                Ok(v) => match v.get("answer").and_then(|a| a.as_str()) {
                    Some(answer) => {
                        let props: Vec<Proposal> = v.get("proposals").cloned().and_then(|p| serde_json::from_value(p).ok()).unwrap_or_default();
                        let cards = with_store(|o, _| {
                            o.with(|| {
                                props
                                    .into_iter()
                                    .map(|p| Card { p, state: RwSignal::new(PState::Pending), message: RwSignal::new(String::new()), href: RwSignal::new(None) })
                                    .collect()
                            })
                        });
                        Turn { user: false, text: answer.to_string(), error: false, cards }
                    }
                    None => Turn { user: false, text: "Something went wrong. Try again.".into(), error: true, cards: vec![] },
                },
                Err(e) if e.signed_out() => return,
                Err(e) if e.error == "Can't reach the server" => Turn { user: false, text: "Couldn’t reach Omnexiar — check your connection.".into(), error: true, cards: vec![] },
                Err(e) => Turn { user: false, text: e.error, error: true, cards: vec![] },
            };
            turns.update(|ts| ts.push(turn));
            busy.set(false);
        });
    };

    let wide = RwSignal::new(false);
    let empty = Memo::new(move |_| turns.with(|t| t.is_empty()));
    let send = Callback::new(move |text: String| ask(text));
    let first_name = use_context::<RwSignal<Option<Me>>>()
        .and_then(|m| m.get_untracked())
        .and_then(|m| m.name.split_whitespace().next().map(String::from))
        .unwrap_or_default();
    let suggestions = StoredValue::new(suggestions);
    let new_chat = move |_| {
        turns.set(Vec::new());
        q.set(String::new());
    };

    view! {
        <aside role="dialog" aria-label="Ask Omnexiar" aria-modal="false"
            class=move || if wide.get() {
                "fixed z-[90] inset-0 pt-[env(safe-area-inset-top)] pb-[env(safe-area-inset-bottom)] md:p-0 md:inset-auto md:top-[62px] md:right-3 md:bottom-3 md:w-[min(760px,calc(100vw-24px))] md:rounded-[28px] bg-surface shadow-[0_16px_40px_-8px_rgba(0,0,0,0.6)] flex flex-col"
            } else {
                "fixed z-[90] inset-0 pt-[env(safe-area-inset-top)] pb-[env(safe-area-inset-bottom)] md:p-0 md:inset-auto md:top-[62px] md:right-3 md:bottom-3 md:w-[420px] md:rounded-[28px] bg-surface shadow-[0_16px_40px_-8px_rgba(0,0,0,0.6)] flex flex-col"
            }>
            <div class="flex items-center gap-2 px-3 h-16 shrink-0">
                <button type="button" on:click=new_chat disabled=move || empty.get() || busy.get()
                    title="New chat" aria-label="New chat"
                    class="size-10 grid place-items-center rounded-full bg-surface-2 text-muted hover:text-fg hover:bg-hover disabled:opacity-40 disabled:hover:bg-surface-2 disabled:hover:text-muted">
                    <span class="contents" inner_html=NEW_CHAT></span>
                </button>
                <span class="flex-1"></span>
                <div class="flex items-center gap-0.5 rounded-full bg-surface-2 p-1">
                    <button type="button" on:click=move |_| wide.update(|w| *w = !*w)
                        aria-pressed=move || wide.get().to_string() title=move || if wide.get() { "Make narrower" } else { "Make wider" }
                        aria-label=move || if wide.get() { "Make the panel narrower" } else { "Make the panel wider" }
                        class="hidden md:grid size-9 place-items-center rounded-full text-muted hover:text-fg hover:bg-hover">
                        {move || if wide.get() { view! { <span class="contents" inner_html=SHRINK></span> } } else { view! { <span class="contents" inner_html=EXPAND></span> } }}
                    </button>
                    <button type="button" on:click=move |_| close() aria-label="Close Ask Omnexiar" title="Close"
                        class="size-9 grid place-items-center rounded-full text-muted hover:text-fg hover:bg-hover">
                        <span class="contents" inner_html=X></span>
                    </button>
                </div>
            </div>
            {move || if empty.get() {
                let hello = if first_name.is_empty() { "Hello 👋".to_string() } else { format!("Hello {first_name} 👋") };
                view! {
                    <div class="flex-1 min-h-0 overflow-y-auto px-5 flex flex-col">
                        <div class="my-auto w-full max-w-[560px] mx-auto flex flex-col items-center gap-6 py-8">
                            <div class="relative size-24 grid place-items-center" aria-hidden="true">
                                <span class="absolute -inset-8 rounded-full bg-[radial-gradient(circle,rgba(18,104,220,0.45)_0%,rgba(18,104,220,0)_68%)]"></span>
                                <img src="/brand/omnexiar-symbol.svg" alt="" width="72" height="72" class="relative size-[72px] select-none" draggable="false" />
                            </div>
                            <h2 class="text-[28px] leading-[1.2] font-semibold tracking-[-0.3px] text-center">{hello}</h2>
                            <div class="w-full"><Composer input_ref=input_ref send=send /></div>
                            {has_suggestions.then(|| view! {
                                <div class="flex flex-wrap justify-center gap-2">
                                    {suggestions.get_value().into_iter().map(|s| {
                                        let label = s.clone();
                                        view! {
                                            <button type="button" on:click=move |_| ask(s.clone()) disabled=move || busy.get()
                                                class="min-h-9 rounded-full bg-surface-2 px-3.5 text-xs leading-[1.5] font-medium text-muted hover:text-fg hover:bg-hover text-left">{label}</button>
                                        }
                                    }).collect_view()}
                                </div>
                            })}
                        </div>
                    </div>
                }.into_any()
            } else {
                view! {
                    <div node_ref=list_ref class="flex-1 min-h-0 overflow-y-auto px-5 pt-2 pb-4" aria-live="polite"
                        on:click=move |e| {
                            // On a phone the panel covers the page: following a link in an answer closes it.
                            if !crate::mobile_shell::is_phone() { return; }
                            let on_link = e.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()).and_then(|t| t.closest("a").ok().flatten()).is_some();
                            if on_link { open.set(false); }
                        }>
                        <div class="w-full max-w-[640px] mx-auto flex flex-col gap-4">
                            {move || turns.get().into_iter().map(|t| if t.user {
                                view! { <p class="self-end max-w-[85%] rounded-[20px] bg-surface-2 px-4 py-2.5 text-sm leading-[1.5] whitespace-pre-wrap break-words">{t.text.clone()}</p> }.into_any()
                            } else {
                                let cls = if t.error { "text-sm leading-[1.6] whitespace-pre-wrap break-words text-delayed" } else { "text-sm leading-[1.6] whitespace-pre-wrap break-words text-fg" };
                                view! {
                                    <div class="flex gap-3 min-w-0">
                                        <img src="/brand/omnexiar-symbol.svg" alt="" aria-hidden="true" width="24" height="24" class="size-6 shrink-0 mt-0.5 select-none" draggable="false" />
                                        <div class="flex-1 min-w-0 flex flex-col gap-3">
                                            <div class=cls>{rich(&t.text)}</div>
                                            {t.cards.iter().cloned().map(|c| view! { <ProposalCard c=c /> }).collect_view()}
                                        </div>
                                    </div>
                                }.into_any()
                            }).collect_view()}
                            <Show when=move || busy.get()>
                                <p class="pl-9 text-xs text-muted" role="status">"Looking it up…"</p>
                            </Show>
                        </div>
                    </div>
                    <div class="shrink-0 px-4"><div class="w-full max-w-[640px] mx-auto"><Composer input_ref=input_ref send=send /></div></div>
                }.into_any()
            }}
            <p class="shrink-0 px-6 py-3 text-center text-xs leading-[1.5] text-faint">"AI can make mistakes. Double-check before acting on it."</p>
        </aside>
    }
}

/// The message box: a growing text area, the privacy note behind the shield, dictation where the browser has it, Send.
#[component]
fn Composer(input_ref: NodeRef<html::Textarea>, send: Callback<String>) -> impl IntoView {
    let Store { q, busy, .. } = store();
    let privacy = RwSignal::new(false);
    let listening = RwSignal::new(false);
    let rec = StoredValue::new_local(None::<JsValue>);
    let base = StoredValue::new(String::new());
    let can_speak = speech_ctor().is_some();
    let fit = move || {
        if let Some(t) = input_ref.get_untracked() {
            let s = web_sys::HtmlElement::style(&t);
            let _ = s.set_property("height", "auto");
            let _ = s.set_property("height", &format!("{}px", t.scroll_height().clamp(24, 160)));
        }
    };
    Effect::new(move |_| {
        q.track();
        fit();
    });
    let submit = move || {
        if listening.get_untracked() {
            if let Some(r) = rec.get_value() { let _ = call0(&r, "stop"); }
        }
        let text = q.get_untracked();
        if text.trim().is_empty() || busy.get_untracked() {
            return;
        }
        send.run(text);
    };
    let mic = move |_| {
        if listening.get_untracked() {
            if let Some(r) = rec.get_value() { let _ = call0(&r, "stop"); }
            return;
        }
        if rec.with_value(|r| r.is_none()) {
            let Some(ctor) = speech_ctor() else { return };
            let Ok(r) = js_sys::Reflect::construct(&ctor, &js_sys::Array::new()) else { return };
            let set = |k: &str, v: &JsValue| { let _ = js_sys::Reflect::set(&r, &k.into(), v); };
            set("interimResults", &true.into());
            set("continuous", &false.into());
            let on_result = Closure::<dyn FnMut(JsValue)>::new(move |e: JsValue| {
                let heard = transcript(&e);
                let b = base.try_get_value().unwrap_or_default();
                q.try_set(if b.trim().is_empty() { heard } else { format!("{} {}", b.trim_end(), heard.trim_start()) });
            });
            set("onresult", on_result.as_ref());
            on_result.forget();
            let on_end = Closure::<dyn FnMut(JsValue)>::new(move |_| { listening.try_set(false); });
            set("onend", on_end.as_ref());
            set("onerror", on_end.as_ref());
            on_end.forget();
            rec.set_value(Some(r));
        }
        base.set_value(q.get_untracked());
        if let Some(r) = rec.get_value() {
            if call0(&r, "start").is_ok() { listening.set(true); }
        }
    };
    on_cleanup(move || {
        if let Some(Some(r)) = rec.try_get_value() { let _ = call0(&r, "abort"); }
    });
    view! {
        <form on:submit=move |e| { e.prevent_default(); submit(); } class="rounded-[24px] bg-surface-2 focus-within:ring-0 focus-within:bg-hover px-4 pt-3.5 pb-2 flex flex-col gap-2">
            <Show when=move || privacy.get()>
                <p id="ask-privacy" class="flex gap-2 text-xs leading-[1.5] text-muted">
                    <span class="contents" inner_html=SHIELD></span>
                    "It only sees what you can see. It can suggest changes, and nothing happens until you press Confirm."
                </p>
            </Show>
            <textarea node_ref=input_ref rows="1" maxlength="1000" prop:value=move || q.get()
                on:input=move |e| q.set(event_target_value(&e))
                on:keydown=move |e: leptos::ev::KeyboardEvent| if e.key() == "Enter" && !e.shift_key() && !e.is_composing() { e.prevent_default(); submit(); }
                placeholder="Ask anything, or ask it to set something up" aria-label="Ask a question"
                class="w-full min-h-6 max-h-40 resize-none bg-transparent text-[15px] leading-[1.6] text-fg outline-none focus-visible:outline-none placeholder:text-faint"></textarea>
            <div class="flex items-center gap-1 -mx-2">
                <button type="button" on:click=move |_| privacy.update(|p| *p = !*p)
                    aria-expanded=move || privacy.get().to_string() aria-controls="ask-privacy" title="What it can see"
                    aria-label="What Ask Omnexiar can see"
                    class="size-10 grid place-items-center rounded-full text-subtle hover:text-fg hover:bg-hover">
                    <span class="contents" inner_html=SHIELD_BTN></span>
                </button>
                <span class="flex-1"></span>
                {can_speak.then(|| view! {
                    <button type="button" on:click=mic
                        aria-pressed=move || listening.get().to_string()
                        title=move || if listening.get() { "Stop dictation" } else { "Dictate" }
                        aria-label=move || if listening.get() { "Stop dictation" } else { "Dictate a message" }
                        class=move || if listening.get() { "size-10 grid place-items-center rounded-full bg-brand-subtle text-brand-text" } else { "size-10 grid place-items-center rounded-full text-subtle hover:text-fg hover:bg-hover" }>
                        <span class="contents" inner_html=MIC></span>
                    </button>
                })}
                <button type="submit" aria-label="Send" title="Send"
                    disabled=move || busy.get() || q.with(|q| q.trim().is_empty())
                    class="size-10 grid place-items-center rounded-full bg-brand text-white hover:bg-brand-600 disabled:bg-track disabled:text-faint">
                    <span class="contents" inner_html=ARROW_UP></span>
                </button>
            </div>
        </form>
    }
}

/// The browser's speech recognition constructor (Chrome, Edge and Safari have one; Firefox doesn't).
fn speech_ctor() -> Option<js_sys::Function> {
    let w: JsValue = window().into();
    ["SpeechRecognition", "webkitSpeechRecognition"].iter().find_map(|n| {
        js_sys::Reflect::get(&w, &(*n).into()).ok().filter(|v| v.is_function()).map(|v| v.unchecked_into())
    })
}

fn call0(target: &JsValue, method: &str) -> Result<JsValue, JsValue> {
    js_sys::Reflect::get(target, &method.into())?.dyn_into::<js_sys::Function>()?.call0(target)
}

/// Everything heard so far in this dictation, interim words included.
fn transcript(e: &JsValue) -> String {
    let Ok(results) = js_sys::Reflect::get(e, &"results".into()) else { return String::new() };
    let n = js_sys::Reflect::get(&results, &"length".into()).ok().and_then(|v| v.as_f64()).unwrap_or(0.0) as u32;
    (0..n)
        .filter_map(|i| js_sys::Reflect::get_u32(&results, i).ok())
        .filter_map(|r| js_sys::Reflect::get_u32(&r, 0).ok())
        .filter_map(|a| js_sys::Reflect::get(&a, &"transcript".into()).ok()?.as_string())
        .collect::<Vec<_>>()
        .join("")
}

#[component]
fn ProposalCard(c: Card) -> impl IntoView {
    let Card { p, state, message, href } = c;
    let id = p.id.clone();
    let confirm = {
        let id = id.clone();
        move |_| {
            let id = id.clone();
            state.set(PState::Running);
            spawn_local(async move {
                match api::post::<Value, _>("/api/ask/confirm", &json!({ "id": id })).await {
                    Ok(v) => match v.get("ok").and_then(|o| o.as_str()) {
                        Some(ok) => {
                            message.set(ok.to_string());
                            href.set(v.get("href").and_then(|h| h.as_str()).map(String::from));
                            state.set(PState::Done);
                        }
                        None => {
                            message.set(v.get("error").and_then(|e| e.as_str()).unwrap_or("Something went wrong. Try again.").to_string());
                            state.set(PState::Failed);
                        }
                    },
                    Err(e) if e.signed_out() => {}
                    Err(e) if e.error == "Can't reach the server" => {
                        message.set("Couldn’t reach Omnexiar. Try again.".into());
                        state.set(PState::Failed);
                    }
                    Err(e) => {
                        message.set(e.error);
                        state.set(PState::Failed);
                    }
                }
            });
        }
    };
    let cancel = move |_| {
        let id = id.clone();
        state.set(PState::Cancelled);
        // On failure the proposal simply expires.
        spawn_local(async move {
            let _ = api::post::<Value, _>("/api/ask/cancel", &json!({ "id": id })).await;
        });
    };
    let running = move || state.get() == PState::Running;
    view! {
        <section role="group" aria-label=format!("Proposed change: {}", p.title) class="min-w-0 rounded-2xl bg-surface-2 p-4 flex flex-col gap-3">
            <p class="text-xs font-semibold text-muted">"Proposed change"</p>
            <h3 class="text-sm font-semibold leading-[1.4] break-words">{p.title.clone()}</h3>
            {(!p.lines.is_empty()).then(|| view! {
                <dl class="flex flex-col gap-1.5 min-w-0">
                    {p.lines.iter().map(|l| view! {
                        <div class="flex gap-3 min-w-0">
                            <dt class="w-20 shrink-0 text-xs leading-[1.5] text-muted">{l.label.clone()}</dt>
                            <dd class="min-w-0 flex-1 text-sm leading-[1.5] break-words">{l.value.clone()}</dd>
                        </div>
                    }).collect_view()}
                </dl>
            })}
            {p.warnings.iter().map(|w| view! { <p class="text-xs leading-[1.5] text-delayed break-words"><span aria-hidden="true">"⚠ "</span>{w.clone()}</p> }).collect_view()}
            <Show when=move || matches!(state.get(), PState::Pending | PState::Running)>
                <div class="flex justify-end gap-2">
                    <button type="button" class="btn-ghost btn-sm min-h-9" disabled=running on:click=cancel.clone()>"Cancel"</button>
                    <button type="button" class="btn-primary btn-sm min-h-9" disabled=running on:click=confirm.clone()>{move || if running() { "Working…" } else { "Confirm" }}</button>
                </div>
            </Show>
            <Show when=move || state.get() == PState::Done>
                <div class="flex flex-wrap items-center gap-2 min-w-0">
                    <span class="tag-done">"Done"</span>
                    <span class="min-w-0 text-sm break-words">{move || message.get()}</span>
                    {move || href.get().filter(|h| in_app(h)).map(|h| view! {
                        <A href=h attr:class="text-sm text-brand-text underline underline-offset-2 hover:no-underline">"Open"</A>
                    })}
                </div>
            </Show>
            <Show when=move || state.get() == PState::Failed>
                <div class="flex flex-col gap-1">
                    <p class="text-sm text-delayed break-words">{move || message.get()}</p>
                    <p class="text-xs text-muted">"Nothing else was changed. Ask again to retry."</p>
                </div>
            </Show>
            <Show when=move || state.get() == PState::Cancelled>
                <p class="text-xs text-muted">"Cancelled."</p>
            </Show>
        </section>
    }
}
