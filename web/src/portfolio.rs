//! Projects → Portfolio (src/app/(app)/boards/portfolio/page.tsx). Every project with its schedule, health, progress,
//! budget burn, forecast margin (owners, Finance and managers) and next milestone; filter and CSV export.
//! The server lays out the schedule. Desktop layout only (the phone layout isn't ported).
use crate::clients::{b, s};
use crate::ui::{lucide, Svg};
use crate::{api, Avatar};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::use_query_map;
use serde_json::Value;

const EMPTY_PRIMARY: &str = "inline-flex items-center justify-center h-control px-4 rounded-full bg-brand text-white text-xs leading-[1.3] font-medium hover:bg-brand-600";
const FILTERS: [(&str, &str); 3] = [("all", "All"), ("client", "Client work"), ("internal", "Internal")];

fn n(v: &Value, k: &str) -> f64 { v[k].as_f64().unwrap_or(0.0) }

/// Schedule bars: solid board colour with dark text; darker colours are lightened so the label keeps AA contrast.
fn bar_fill(hex: &str) -> String {
    let h = hex.trim().trim_start_matches('#');
    let Ok(v) = u32::from_str_radix(h, 16) else { return hex.to_string() };
    if h.len() != 6 { return hex.to_string(); }
    let ch = [(v >> 16) & 255, (v >> 8) & 255, v & 255].map(|x| { let c = x as f64 / 255.0; if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) } });
    let lum = 0.2126 * ch[0] + 0.7152 * ch[1] + 0.0722 * ch[2];
    if lum >= 0.3 { hex.to_string() } else { format!("color-mix(in srgb, {hex} 55%, white)") }
}

fn meter(pct: i64, warn: bool, wide: bool) -> impl IntoView {
    let outer = format!("h-1.5 rounded-full bg-track overflow-hidden shrink-0 {}", if wide { "w-[100px]" } else { "w-[90px]" });
    let inner = format!("block h-full rounded-full {}", if warn { "bg-warning" } else { "bg-brand" });
    view! { <span class=outer aria-hidden="true"><span class=inner style=format!("width: {}%", pct.clamp(0, 100))></span></span> }
}

#[component]
pub fn PortfolioPage() -> impl IntoView {
    let query = use_query_map();
    let f = Memo::new(move |_| query.with(|q| match q.get("f").as_deref() { Some("client") => "client", Some("internal") => "internal", _ => "all" }));
    let data = RwSignal::new(None::<Result<Value, String>>);
    Effect::new(move |_| {
        let f = f.get();
        spawn_local(async move {
            let url = if f == "all" { "/api/portfolio".to_string() } else { format!("/api/portfolio?f={f}") };
            match api::get::<Value>(&url).await {
                Ok(v) => { data.try_set(Some(Ok(v))); }
                Err(e) if e.signed_out() => {}
                Err(e) => { data.try_set(Some(Err(e.error))); }
            }
        });
    });
    document().set_title("Portfolio");
    let href = |k: &str| if k == "all" { "/boards/portfolio".to_string() } else { format!("/boards/portfolio?f={k}") };
    let export = move || if f.get() == "all" { "/api/portfolio/export".to_string() } else { format!("/api/portfolio/export?f={}", f.get()) };
    view! {
        <div class="page space-y-8">
            <div class="flex flex-wrap lg:flex-nowrap items-start gap-4 [&>*:not(:first-child)]:shrink-0">
                <div class="mr-auto min-w-0 lg:flex-1">
                    <h1 class="h1">"Projects"</h1>
                    <p class="text-sm leading-[1.5] text-muted mt-1">{move || {
                        let c = data.with(|d| d.as_ref().and_then(|d| d.as_ref().ok()).map(|v| v["count"].as_i64().unwrap_or(0)).unwrap_or(0));
                        format!("All {c} project{} in one place: health, budget burn and schedule.", if c == 1 { "" } else { "s" })
                    }}</p>
                </div>
                <div class="flex items-start gap-3">
                    <nav aria-label="Filter projects" class="seg bg-surface">
                        {FILTERS.into_iter().map(|(k, label)| view! {
                            <A href=href(k) attr:aria-current=move || (f.get() == k).then_some("page")
                                attr:class=move || if f.get() == k { "seg-item bg-surface-2 text-fg" } else { "seg-item" }>{label}</A>
                        }).collect_view()}
                    </nav>
                    <a href=export class="btn-secondary btn-sm" download>"Export"</a>
                </div>
                <nav aria-label="Projects view" class="seg">
                    <A href="/projects" attr:class="seg-item">"All projects"</A>
                    <A href="/boards/portfolio" attr:aria-current="page" attr:class="seg-item seg-on">"Portfolio"</A>
                </nav>
            </div>
            {move || match data.get() {
                None => view! { <div class="flex flex-col gap-4"><crate::ui::SkelCards n=4 /><div class="card"><crate::ui::SkelRows rows=4 /></div></div> }.into_any(),
                Some(Err(e)) => view! { <p class="text-sm text-delayed">{e}</p> }.into_any(),
                Some(Ok(v)) => body(v).into_any(),
            }}
        </div>
    }
}

fn body(v: Value) -> impl IntoView {
    let rows = v["rows"].as_array().cloned().unwrap_or_default();
    let any = v["count"].as_i64().unwrap_or(0) > 0;
    if rows.is_empty() {
        return view! {
            <section class="card px-6 pt-5 pb-6 flex flex-col gap-3">
                <span class="self-start rounded-full bg-surface-2 px-2 py-0.5 text-xs leading-[1.3] font-medium text-status-new">"Portfolio"</span>
                <div class="flex flex-col items-center gap-2.5 pt-6 pb-2 text-center">
                    <span class="size-14 rounded-full bg-brand-subtle grid place-items-center"><Svg html=lucide(lucide::KANBAN, "size-6 text-brand-text") /></span>
                    <h3 class="text-base leading-[1.4] font-semibold text-fg">{if any { "No projects match this filter" } else { "Start your first project" }}</h3>
                    <p class="text-xs leading-[1.5] text-muted max-w-[420px]">{if any { "Set a client on a project (project menu → Name, colour & details) to see it under Client work." } else { "A project holds its boards’ tasks, timeline and finances." }}</p>
                    <div class="flex flex-wrap justify-center gap-2">
                        {if any { view! { <A href="/boards/portfolio" attr:class=EMPTY_PRIMARY>"Show all projects"</A> }.into_any() }
                         else { view! { <A href="/projects" attr:class=EMPTY_PRIMARY>"Create project"</A> }.into_any() }}
                    </div>
                </div>
            </section>
        }.into_any();
    }
    let months = v["months"].as_array().cloned().unwrap_or_default();
    let show_margin = b(&v, "showMargin");
    let line_h = rows.len() * 40 + 24;
    let today = s(&v, "today");
    let today_pos = n(&v, "todayPos");
    let worst = v["worst"]["text"].as_str().map(String::from);
    let mut heads = vec!["Project", "Owner", "Health", "Progress", "Budget used"];
    if show_margin { heads.push("Forecast margin"); }
    heads.push("Next milestone");
    view! {
        <section class="card p-6">
            <h2 class="text-base leading-[1.4] font-semibold">"Schedule"</h2>
            <p class="text-xs leading-[1.5] text-muted">{format!("{} · today is {}", s(&v, "axis"), today)}</p>
            <div class="mt-4 grid grid-cols-[272px_1fr]">
                <div></div>
                <div class="relative h-5">
                    {months.iter().map(|m| view! { <span class="absolute top-0 pl-1 text-xs leading-[1.3] font-semibold text-muted" style=format!("left: {}%", n(m, "pos"))>{s(m, "label")}</span> }).collect_view()}
                </div>
                {rows.clone().into_iter().map(|r| {
                    let (l, w) = (n(&r, "left"), n(&r, "width"));
                    let (id, color, name, range) = (s(&r, "id"), s(&r, "color"), s(&r, "name"), s(&r, "range"));
                    let (dot, fill, title) = (format!("background: {color}"), format!("left: {l}%; width: {w}%; min-width: max-content; background: {}", bar_fill(&color)), range.clone());
                    let cls = format!("absolute z-10 top-2 h-6 px-2 flex items-center text-xs leading-[1.5] text-ink whitespace-nowrap {}", if b(&r, "clipped") { "rounded-l-md" } else { "rounded-md" });
                    view! {
                        <div class="contents">
                            <A href=format!("/boards/{id}?view=timeline") attr:class="flex items-center gap-2 h-10 text-xs leading-[1.5] hover:text-brand-text truncate pr-3">
                                <span class="size-2 rounded-full shrink-0" style=dot></span>{name}
                            </A>
                            <div class="relative h-10">
                                <span class=cls title=title style=fill>{range}</span>
                            </div>
                        </div>
                    }
                }).collect_view()}
                <div></div>
                <div class="relative h-5">
                    {months.iter().map(|m| view! { <span class="absolute w-px bg-line" style=format!("left: {}%; bottom: 0; height: {line_h}px", n(m, "pos")) aria-hidden="true"></span> }).collect_view()}
                    <span class="absolute z-0 w-0.5 bg-brand" style=format!("left: {today_pos}%; bottom: 0; height: {line_h}px") aria-label=format!("Today, {today}")></span>
                </div>
            </div>
        </section>

        <section class="card overflow-x-auto">
            <table class="w-full text-sm min-w-[980px] table-fixed">
                <colgroup>
                    <col class="w-[294px]" /><col class="w-[136px]" /><col class="w-[116px]" /><col class="w-[146px]" /><col class="w-[216px]" />
                    {show_margin.then(|| view! { <col class="w-[96px]" /> })}<col />
                </colgroup>
                <thead class="bg-surface-2/40">
                    <tr class="text-left">
                        {heads.iter().enumerate().map(|(i, t)| view! { <th class=if i == 0 { "th-cell text-xs py-3 pr-4 pl-6" } else { "th-cell text-xs py-3 pr-4" }>{*t}</th> }).collect_view()}
                    </tr>
                </thead>
                <tbody class="divide-y divide-line border-t border-line">
                    {rows.into_iter().map(|r| {
                        let (id, color, name, client) = (s(&r, "id"), s(&r, "color"), s(&r, "name"), r["client"].as_str().unwrap_or("Internal").to_string());
                        let r = &r;
                        let pct = r["pct"].as_i64().unwrap_or(0);
                        let warn = b(r, "warn");
                        let budget = r["budgetHours"].as_i64();
                        let used = r["usedH"].as_i64().unwrap_or(0);
                        let has_client = r["client"].is_string();
                        let margin = r["margin"].as_i64();
                        let next = r["next"].as_str().map(String::from);
                        view! {
                            <tr class="h-[73px] hover:bg-surface-2/40">
                                <td class="pl-6 pr-4 py-3">
                                    <A href=format!("/boards/{id}") attr:class="flex gap-2 items-center min-w-0">
                                        <span class="size-2.5 rounded-full shrink-0" style=format!("background: {color}")></span>
                                        <span class="min-w-0"><span class="block font-semibold leading-[1.5] truncate">{name}</span>
                                            <span class="block text-xs leading-[1.5] text-muted truncate">{client}</span></span>
                                    </A>
                                </td>
                                <td class="pr-4"><span class="flex items-center gap-2 text-xs text-muted"><Avatar name=s(r, "owner") size=24 />{s(r, "ownerFirst")}</span></td>
                                <td class="pr-4"><span class=s(r, "healthClass")>{s(r, "healthLabel")}</span></td>
                                <td class="pr-4">
                                    <span class="flex items-center gap-2">{meter(pct, false, false)}<span class="text-xs tabular-nums w-9">{format!("{pct}%")}</span></span>
                                    <span class="sr-only">{format!("{} of {} tasks done", r["done"], r["total"])}</span>
                                </td>
                                <td class="pr-4">
                                    {match budget {
                                        Some(bh) if bh != 0 => view! {
                                            <span class="flex items-center gap-2">{meter(r["bp"].as_i64().unwrap_or(0), warn, true)}
                                                <span class=if warn { "text-xs tabular-nums whitespace-nowrap text-warning" } else { "text-xs tabular-nums whitespace-nowrap" }>{format!("{used} / {bh} h")}</span></span>
                                        }.into_any(),
                                        _ => view! { <span class="text-xs text-muted" title=format!("{used} h logged")>{if has_client { "No budget" } else { "No budget · internal" }}</span> }.into_any(),
                                    }}
                                </td>
                                {show_margin.then(|| view! { <td class="pr-4 text-xs tabular-nums">{margin.map(|m| format!("{m}%")).unwrap_or("—".into())}</td> })}
                                <td class="pr-6 text-xs text-muted truncate">{match next { Some(t) => view! { <span>{t}</span> }.into_any(), None => view! { <span class="text-faint">"—"</span> }.into_any() }}</td>
                            </tr>
                        }
                    }).collect_view()}
                </tbody>
            </table>
        </section>

        {worst.map(|t| view! {
            <p class="rounded-lg bg-warning-bg px-4 py-3 flex items-center gap-2 text-xs leading-[1.5]" role="note">
                <Svg html=r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="var(--color-warning)" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="size-4 shrink-0 text-warning-bg" aria-hidden="true"><circle cx="12" cy="12" r="10"/><polyline points="12 6 12 12 16 14"/></svg>"# />
                <span>{t}</span>
            </p>
        })}
    }.into_any()
}
