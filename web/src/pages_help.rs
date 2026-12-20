//! Help & docs (app/(app)/help, help/[slug], components/help/HelpBlocks.tsx). The documents are built into the
//! server; it returns them as note blocks plus the in-app address of every relative link it allows.
//! Everything is rendered as elements: no raw HTML is ever produced from the document text.
use crate::api;
use crate::ui::{lucide, Svg};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::use_params_map;
use serde_json::{Map, Value};

const LINK: &str = "text-brand-text underline underline-offset-2 hover:no-underline";
const ARROW_LEFT: &str = r#"<path d="m12 19-7-7 7-7"/><path d="M19 12H5"/>"#;

pub fn heading_id(text: &str) -> String {
    let t: String = text.chars().filter(|c| *c != '*' && *c != '`').collect::<String>().to_lowercase();
    let mut out = String::new();
    let mut dash = false;
    for c in t.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() { out.push(c); dash = false; } else if !dash { out.push('-'); dash = true; }
    }
    out.trim_matches('-').chars().take(60).collect()
}

fn page_load(url: String) -> RwSignal<Option<Result<Value, api::ApiErr>>> {
    let data = RwSignal::new(None);
    spawn_local(async move {
        match api::get::<Value>(&url).await {
            Err(e) if e.signed_out() => {}
            r => { data.try_set(Some(r)); }
        }
    });
    data
}

#[component]
pub fn HelpPage() -> impl IntoView {
    let data = page_load("/api/help".into());
    view! {
        <div class="page space-y-6 max-w-[800px]">
            <div>
                <h1 class="text-[28px] leading-[1.2] font-bold tracking-[-0.5px]">"Help & docs"</h1>
                <p class="text-xs leading-[1.5] text-muted mt-1">"How Omnexiar works, from the people who use it to the people who run it."</p>
            </div>
            {move || match data.get() {
                None => view! { <p class="text-sm text-muted">"Loading…"</p> }.into_any(),
                Some(Err(e)) => view! { <p class="text-sm text-muted" role="alert">{e.error}</p> }.into_any(),
                Some(Ok(v)) => {
                    let groups = v["groups"].as_array().cloned().unwrap_or_default();
                    if groups.is_empty() {
                        return view! { <p class="card p-6 text-sm text-muted">"The documentation isn’t installed on this server."</p> }.into_any();
                    }
                    groups.into_iter().map(|g| {
                        let name = g["group"].as_str().unwrap_or("").to_string();
                        let (hid, hid2) = (format!("h-{name}"), format!("h-{name}"));
                        let docs = g["docs"].as_array().cloned().unwrap_or_default();
                        view! {
                            <section aria-labelledby=hid2 class="card p-6 flex flex-col gap-2">
                                <h2 id=hid class="text-base leading-[1.4] font-semibold">{name}</h2>
                                <ul class="flex flex-col">
                                    {docs.into_iter().map(|d| {
                                        let href = format!("/help/{}", d["slug"].as_str().unwrap_or(""));
                                        view! { <li class="border-t border-line first:border-t-0"><A href=href attr:class="flex items-center min-h-11 text-sm font-medium text-brand-text hover:underline">{d["title"].as_str().unwrap_or("").to_string()}</A></li> }
                                    }).collect_view()}
                                </ul>
                            </section>
                        }
                    }).collect_view().into_any()
                }
            }}
        </div>
    }
}

#[component]
pub fn HelpDocPage() -> impl IntoView {
    let params = use_params_map();
    let slug = move || params.with(|p| p.get("slug").unwrap_or_default());
    let data = RwSignal::new(None::<Result<Value, api::ApiErr>>);
    Effect::new(move |_| {
        let s = slug();
        data.set(None);
        spawn_local(async move {
            match api::get::<Value>(&format!("/api/help/{s}")).await {
                Err(e) if e.signed_out() => {}
                r => {
                    if let Ok(v) = &r { if let Some(d) = window().document() { d.set_title(&format!("{} · Help & docs", v["title"].as_str().unwrap_or(""))); } }
                    data.try_set(Some(r));
                    // Jump to the heading named in the address once the document is on the page.
                    let hash = window().location().hash().unwrap_or_default();
                    if hash.len() > 1 {
                        request_animation_frame(move || {
                            if let Some(el) = window().document().and_then(|d| d.get_element_by_id(&hash[1..])) { el.scroll_into_view(); }
                        });
                    }
                }
            }
        });
    });
    view! {
        {move || match data.get() {
            None => view! { <div class="page"><p class="text-sm text-muted">"Loading…"</p></div> }.into_any(),
            Some(Err(e)) if e.status == 404 => crate::chat_parts::not_found().into_any(),
            Some(Err(e)) => view! { <div class="page"><p class="text-sm text-muted" role="alert">{e.error}</p></div> }.into_any(),
            Some(Ok(v)) => {
                let blocks = v["blocks"].as_array().cloned().unwrap_or_default();
                let links = v["links"].as_object().cloned().unwrap_or_default();
                view! {
                    <div class="page space-y-6 max-w-[800px]">
                        <A href="/help" attr:class="inline-flex items-center gap-1.5 min-h-11 -my-2 text-sm font-semibold text-brand-text hover:underline">
                            <Svg html=lucide(ARROW_LEFT, "size-4") />"Help & docs"
                        </A>
                        <article class="card p-6 flex flex-col gap-3 min-w-0" data-help-doc="">{help_blocks(blocks, links)}</article>
                    </div>
                }.into_any()
            }
        }}
    }
}

/// **bold**, `code` and [label](target): https links open in a new tab, relative links only when the server
/// resolved them to a listed document; anything else stays plain text.
fn inline(text: &str, links: &Map<String, Value>) -> AnyView {
    let mut out: Vec<AnyView> = vec![];
    let mut rest = text;
    let mut plain = String::new();
    while !rest.is_empty() {
        let token = if let Some(r) = rest.strip_prefix("**") {
            r.find("**").filter(|&e| e > 0 && !r[..e].contains('*')).map(|e| (2 + e + 2, 0, r[..e].to_string(), String::new()))
        } else if let Some(r) = rest.strip_prefix('`') {
            r.find('`').filter(|&e| e > 0).map(|e| (1 + e + 1, 1, r[..e].to_string(), String::new()))
        } else if let Some(r) = rest.strip_prefix('[') {
            r.find(']').filter(|&e| e > 0 && !r[..e].contains('[')).and_then(|e| {
                let after = &r[e + 1..];
                let t = after.strip_prefix('(')?;
                let close = t.find(')')?;
                let href = &t[..close];
                (!href.is_empty() && !href.contains(char::is_whitespace)).then(|| (1 + e + 1 + 1 + close + 1, 2, r[..e].to_string(), href.to_string()))
            })
        } else { None };
        match token {
            Some((len, kind, inner, href)) => {
                if !plain.is_empty() { out.push(std::mem::take(&mut plain).into_any()); }
                out.push(match kind {
                    0 => view! { <strong class="font-semibold">{inner}</strong> }.into_any(),
                    1 => view! { <code class="rounded bg-surface-2 px-1 py-0.5 text-[0.9em] break-words">{inner}</code> }.into_any(),
                    _ => {
                        let low = href.to_lowercase();
                        if low.starts_with("https://") || low.starts_with("http://") {
                            view! { <a href=href target="_blank" rel="noreferrer" class=LINK>{inner}</a> }.into_any()
                        } else if let Some(doc) = links.get(&href).and_then(|d| d.as_str()) {
                            view! { <A href=doc.to_string() attr:class=LINK>{inner}</A> }.into_any()
                        } else { inner.into_any() }
                    }
                });
                rest = &rest[len..];
            }
            None => {
                let c = rest.chars().next().unwrap();
                plain.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    if !plain.is_empty() { out.push(plain.into_any()); }
    out.into_any()
}

pub fn help_blocks(blocks: Vec<Value>, links: Map<String, Value>) -> impl IntoView {
    let mut out: Vec<AnyView> = vec![];
    let mut i = 0;
    let text = |b: &Value| b["text"].as_str().unwrap_or("").to_string();
    while i < blocks.len() {
        let b = &blocks[i];
        let kind = b["type"].as_str().unwrap_or("p");
        if kind == "bullet" || kind == "numbered" {
            let mut items = vec![];
            while i < blocks.len() && blocks[i]["type"].as_str() == Some(kind) { items.push(text(&blocks[i])); i += 1; }
            let lis = items.iter().map(|t| view! { <li class="text-sm leading-[1.6]">{inline(t, &links)}</li> }).collect_view();
            out.push(if kind == "bullet" {
                view! { <ul class="flex flex-col gap-1 ml-5 list-disc">{lis}</ul> }.into_any()
            } else {
                view! { <ol class="flex flex-col gap-1 ml-5 list-decimal">{lis}</ol> }.into_any()
            });
            continue;
        }
        let t = text(b);
        out.push(match kind {
            "code" => view! { <pre class="text-xs leading-[1.5] rounded-lg bg-surface-2 p-3 overflow-x-auto"><code>{t}</code></pre> }.into_any(),
            "divider" => view! { <hr class="border-line" /> }.into_any(),
            "quote" => view! { <blockquote class="text-sm leading-[1.6] border-l-2 border-line-strong pl-3 text-muted">{inline(&t, &links)}</blockquote> }.into_any(),
            "table" => {
                let rows: Vec<Vec<String>> = b["rows"].as_array().map(|r| r.iter().map(|row| row.as_array().map(|c| c.iter().map(|x| x.as_str().unwrap_or("").to_string()).collect()).unwrap_or_default()).collect()).unwrap_or_default();
                let mut it = rows.into_iter();
                let head = it.next();
                let body: Vec<Vec<String>> = it.collect();
                view! {
                    <div class="overflow-x-auto">
                        <table class="text-sm border-collapse min-w-full">
                            {head.map(|h| view! { <thead><tr>{h.iter().map(|c| view! { <th scope="col" class="border border-line bg-surface-2 px-2 py-1 text-left font-semibold align-top">{inline(c, &links)}</th> }).collect_view()}</tr></thead> })}
                            <tbody>{body.iter().map(|r| view! { <tr>{r.iter().map(|c| view! { <td class="border border-line px-2 py-1 align-top">{inline(c, &links)}</td> }).collect_view()}</tr> }).collect_view()}</tbody>
                        </table>
                    </div>
                }.into_any()
            }
            "h1" => view! { <h1 id=heading_id(&t) class="text-[28px] leading-[1.2] font-bold tracking-[-0.5px]">{inline(&t, &links)}</h1> }.into_any(),
            "h2" => view! { <h2 id=heading_id(&t) class="text-xl leading-[1.3] font-semibold mt-3 scroll-mt-4">{inline(&t, &links)}</h2> }.into_any(),
            "h3" => view! { <h3 id=heading_id(&t) class="text-base leading-[1.4] font-semibold mt-2 scroll-mt-4">{inline(&t, &links)}</h3> }.into_any(),
            _ => view! { <p class="text-sm leading-[1.6] break-words">{inline(&t, &links)}</p> }.into_any(),
        });
        i += 1;
    }
    out
}
