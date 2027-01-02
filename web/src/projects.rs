//! Projects (was "Boards"): every top-level board is a project. Same layout as src/components/boards/BoardsBrowser.tsx.
use crate::{api, first_name, icons, Icon};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::use_navigate;
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectCard {
    id: String,
    name: String,
    description: Option<String>,
    color: String,
    client: Option<String>,
    created_by: String,
    total: i64,
    done: i64,
    updated_at: String,
}

impl ProjectCard {
    fn pct(&self) -> i64 { if self.total > 0 { (self.done * 100 + self.total / 2) / self.total } else { 0 } }
}

pub const BOARD_COLORS: [(&str, &str); 7] = [
    ("#6AA8F8", "Blue"), ("#19EDF2", "Cyan"), ("#B8A6FF", "Violet"), ("#3FD0F0", "Sky"),
    ("#52E08A", "Green"), ("#FFB547", "Amber"), ("#FF7A8A", "Coral"),
];

#[derive(Clone, Copy, PartialEq)]
enum Sort { Updated, Name, Progress }
impl Sort {
    fn label(self) -> &'static str { match self { Sort::Updated => "Last updated", Sort::Name => "Name", Sort::Progress => "Progress" } }
}

#[component]
pub fn Projects() -> impl IntoView {
    let list = RwSignal::new(None::<Result<Vec<ProjectCard>, String>>);
    let grid = RwSignal::new(true);
    let sort = RwSignal::new(Sort::Updated);
    let sort_open = RwSignal::new(false);
    let creating = RwSignal::new(false);
    {
        api::load::<Vec<ProjectCard>>("/api/projects", move |r| {
        if !matches!(&r, Err(e) if e.signed_out()) {
            list.set(Some(r.map_err(|e| e.error)));
        }
    }); };
    let sorted = move || {
        list.get().map(|r| r.map(|mut v| {
            match sort.get() {
                Sort::Updated => v.sort_by(|a, b| b.updated_at.cmp(&a.updated_at)),
                Sort::Name => v.sort_by_key(|p| p.name.to_lowercase()),
                Sort::Progress => v.sort_by_key(|p| std::cmp::Reverse(p.pct())),
            }
            v
        }))
    };
    let seg = |on: bool| if on {
        "h-full flex items-center gap-1 px-4 rounded-full text-xs leading-[1.3] font-medium bg-surface-2 text-fg"
    } else {
        "h-full flex items-center gap-1 px-4 rounded-full text-xs leading-[1.3] font-medium text-muted hover:text-fg"
    };
    view! {
        <div class="page">
            <div class="flex flex-wrap items-start gap-x-4 gap-y-6">
                <div class="flex-1 min-w-[260px]">
                    <h1 class="h1">"Projects"</h1>
                    <p class="text-sm leading-[1.5] text-muted mt-1">"Plan projects, move work across stages, and track time on every task."</p>
                </div>
                <div class="flex flex-wrap items-center gap-3">
                    <div class="flex items-stretch h-control rounded-full border border-line bg-surface overflow-hidden" role="radiogroup" aria-label="View">
                        <button role="radio" aria-checked=move || grid.get().to_string() class=move || seg(grid.get()) on:click=move |_| grid.set(true)>
                            <span class=move || if grid.get() { "contents [&>svg]:text-fg" } else { "contents [&>svg]:text-subtle" } inner_html=icons::GRID></span>"Grid"
                        </button>
                        <button role="radio" aria-checked=move || (!grid.get()).to_string() class=move || seg(!grid.get()) on:click=move |_| grid.set(false)>
                            <span class=move || if grid.get() { "contents [&>svg]:text-subtle" } else { "contents [&>svg]:text-fg" } inner_html=icons::LIST></span>"List"
                        </button>
                    </div>
                    <div class="relative">
                        <button aria-haspopup="menu" aria-expanded=move || sort_open.get().to_string() on:click=move |_| sort_open.update(|o| *o = !*o)
                            class="h-control flex items-center gap-2 px-3 rounded-full border bg-surface-2 text-xs leading-[1.3] font-medium border-line hover:border-line-strong">
                            <Icon svg=icons::SORT /><span class="text-muted">"Sort:"</span><span class="text-fg">{move || sort.get().label()}</span><Icon svg=icons::CARET />
                        </button>
                        <Show when=move || sort_open.get()>
                            <div role="menu" class="absolute right-0 top-12 z-50 w-48 rounded-xl bg-surface border border-line shadow-2xl p-1.5">
                                {[Sort::Updated, Sort::Name, Sort::Progress].into_iter().map(|s| view! {
                                    <button role="menuitemradio" aria-checked=move || (sort.get() == s).to_string()
                                        class="w-full text-left rounded-lg px-3 py-2 text-sm hover:bg-surface-2"
                                        on:click=move |_| { sort.set(s); sort_open.set(false); }>{s.label()}</button>
                                }).collect_view()}
                            </div>
                        </Show>
                    </div>
                    <button class="btn-primary" on:click=move |_| creating.set(true)>"+ New project"</button>
                </div>
                <nav aria-label="Projects view" class="seg">
                    <A href="/projects" attr:aria-current="page" attr:class="seg-item seg-on">"All projects"</A>
                    <A href="/boards/portfolio" attr:class="seg-item">"Portfolio"</A>
                </nav>
                <div class="w-full basis-full order-last">
                    {move || match sorted() {
                        None => view! { <div class="flex flex-col gap-4"><crate::ui::SkelCards n=4 /><div class="card"><crate::ui::SkelRows rows=4 /></div></div> }.into_any(),
                        Some(Err(e)) => view! { <p class="text-sm text-delayed">{e}</p> }.into_any(),
                        Some(Ok(v)) if v.is_empty() => view! {
                            <div class="card p-8 text-center flex flex-col items-center gap-2">
                                <p class="text-base font-semibold">"No projects yet"</p>
                                <p class="text-sm text-muted">"Create a project, then split it into boards."</p>
                            </div>
                        }.into_any(),
                        Some(Ok(v)) if grid.get() => view! {
                            <div class="grid gap-4 sm:grid-cols-2 lg:grid-cols-3">
                                {v.into_iter().map(card).collect_view()}
                            </div>
                        }.into_any(),
                        Some(Ok(v)) => view! {
                            <div class="card divide-y divide-line">
                                {v.into_iter().map(row).collect_view()}
                            </div>
                        }.into_any(),
                    }}
                </div>
            </div>
        </div>
        <Show when=move || creating.get()>
            <NewProject close=Callback::new(move |_| creating.set(false)) />
        </Show>
    }
}

fn card(p: ProjectCard) -> impl IntoView {
    let pct = p.pct();
    view! {
        <A href=format!("/boards/{}", p.id) attr:class="card p-5 hover:border-line-strong transition flex flex-col gap-2 min-w-0">
            <span class="flex items-center gap-2">
                <span class="h-1.5 w-12 rounded-[3px]" style:background=p.color.clone()></span>
                <span class="ml-auto max-w-[60%] truncate rounded-full bg-surface-2 px-2 py-0.5 text-[11px] leading-[1.4] font-medium text-muted">
                    {p.client.clone().unwrap_or_else(|| "Internal".into())}
                </span>
            </span>
            <h2 class="text-base font-semibold leading-[1.4] text-fg truncate">{p.name.clone()}</h2>
            <p class="text-sm leading-[1.5] text-muted truncate">{p.description.clone().unwrap_or_else(|| "No description".into())}</p>
            <div class="pt-2 flex items-start justify-between text-xs leading-[1.5] text-muted whitespace-nowrap">
                <span>{format!("{} tasks · {}% done", p.total, pct)}</span>
                <span>{format!("by {}", first_name(&p.created_by))}</span>
            </div>
            <div class="h-1.5 rounded-full bg-track overflow-hidden">
                <div class="h-full bg-brand" style:width=format!("{pct}%")></div>
            </div>
        </A>
    }
}

fn row(p: ProjectCard) -> impl IntoView {
    let pct = p.pct();
    view! {
        <A href=format!("/boards/{}", p.id) attr:class="flex items-center gap-4 px-5 py-3 hover:bg-surface-2 transition-colors min-w-0">
            <span class="size-2.5 rounded-full shrink-0" style:background=p.color.clone()></span>
            <span class="flex-1 min-w-0 flex flex-col">
                <span class="text-sm leading-[1.5] font-semibold truncate">{p.name.clone()}</span>
                <span class="text-xs leading-[1.5] text-muted truncate">{p.client.clone().unwrap_or_else(|| "Internal".into())}</span>
            </span>
            <span class="hidden sm:block text-xs leading-[1.5] text-muted whitespace-nowrap">{format!("{} tasks", p.total)}</span>
            <span class="w-32 hidden md:block h-1.5 rounded-full bg-track overflow-hidden">
                <span class="block h-full bg-brand" style:width=format!("{pct}%")></span>
            </span>
            <span class="w-10 text-right text-xs leading-[1.5] font-semibold tabular-nums">{format!("{pct}%")}</span>
        </A>
    }
}

/// The dialog shell from src/components/ui/feedback.tsx (Modal, default variant).
#[component]
pub fn Modal(
    /// A plain string, or a signal when the title follows a choice in the dialog.
    #[prop(into)] title: Signal<String>,
    #[prop(optional, into)] description: String,
    /// "520", "600", "lg" … as in feedback.tsx; default "md".
    #[prop(optional)] size: &'static str,
    close: Callback<()>,
    children: Children,
) -> impl IntoView {
    // Phones: the same dialog as a bottom sheet, full width with one scroll (mobile_shell::Sheet handles focus).
    if crate::mobile_shell::is_phone() {
        return view! {
            <crate::mobile_shell::Sheet on_close=close title=title.get_untracked() caption=description>
                <div class="sheet-form px-5 pt-1 pb-4">{children()}</div>
            </crate::mobile_shell::Sheet>
        }.into_any();
    }
    let did = crate::ui::dialog_focus(Some(close));
    let width = match size {
        "sm" => "max-w-sm",
        "lg" => "max-w-2xl",
        "480" => "max-w-[480px]",
        "500" => "max-w-[500px]",
        "520" => "max-w-[520px]",
        "560" => "max-w-[560px]",
        "600" => "max-w-[600px]",
        _ => "max-w-md",
    };
    view! {
        <div class="fixed inset-0 z-[90] bg-black/60 grid place-items-center p-4"
            on:mousedown=move |ev| if ev.target() == ev.current_target() { close.run(()) }>
            <div role="dialog" id=did aria-modal="true" aria-label=move || title.get() tabindex="-1" class=format!("w-full outline-none max-h-[90vh] overflow-y-auto card p-5 shadow-2xl {width}")>
                <div class="flex items-start justify-between gap-4 mb-4">
                    <div>
                        <h2 class="font-semibold text-xl leading-[1.3]">{move || title.get()}</h2>
                        {(!description.is_empty()).then(|| view! { <p class="text-sm text-muted mt-1">{description}</p> })}
                    </div>
                    <button type="button" on:click=move |_| close.run(()) aria-label="Close" class="size-11 shrink-0 grid place-items-center rounded-full text-fg hover:bg-surface-2 -mr-2 -my-[9px]">
                        <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.25" stroke-linecap="round" stroke-linejoin="round" class="size-5" aria-hidden="true">
                            <path d="M18 6 6 18"></path><path d="m6 6 12 12"></path>
                        </svg>
                    </button>
                </div>
                {children()}
            </div>
        </div>
    }.into_any()
}

/// Colour swatches, as in NewBoardForm.tsx.
#[component]
pub fn ColorPicker(color: RwSignal<String>, label: &'static str) -> impl IntoView {
    view! {
        <div>
            <span class="label">"Colour"</span>
            <div class="flex gap-2" role="radiogroup" aria-label=label>
                {BOARD_COLORS.into_iter().map(|(c, name)| view! {
                    <button type="button" role="radio" aria-checked=move || (color.get() == c).to_string() aria-label=name
                        style:background=c on:click=move |_| color.set(c.to_string())
                        class=move || if color.get() == c { "size-7 rounded-full ring-offset-2 ring-2 ring-focus" } else { "size-7 rounded-full ring-offset-2" }></button>
                }).collect_view()}
            </div>
        </div>
    }
}

#[component]
fn NewProject(close: Callback<()>) -> impl IntoView {
    let name = RwSignal::new(String::new());
    let description = RwSignal::new(String::new());
    let color = RwSignal::new(BOARD_COLORS[0].0.to_string());
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let navigate = use_navigate();
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        busy.set(true);
        let navigate = navigate.clone();
        spawn_local(async move {
            let body = json!({ "name": name.get_untracked(), "description": description.get_untracked(), "color": color.get_untracked() });
            match api::post::<Value, _>("/api/projects", &body).await {
                Ok(v) => navigate(&format!("/boards/{}", v["id"].as_str().unwrap_or_default()), Default::default()),
                Err(e) => error.set(Some(e.error)),
            }
            busy.set(false);
        });
    };
    view! {
        <Modal title="New project" close=close
            description="Split it into boards (e.g. Design, Build) from its page. Each board starts with the columns To do, In progress, Review and Done.">
            <form class="space-y-4" on:submit=submit>
                <div>
                    <label class="label" for="project-name">"Name"</label>
                    <input id="project-name" class="input" autofocus required placeholder="e.g. Payments platform"
                        prop:value=name on:input=move |e| name.set(event_target_value(&e)) />
                </div>
                <div>
                    <label class="label" for="project-desc">"Description"</label>
                    <textarea id="project-desc" class="input" rows="3" placeholder="What is this project about?"
                        prop:value=description on:input=move |e| description.set(event_target_value(&e))></textarea>
                </div>
                <ColorPicker color=color label="Project colour" />
                {move || error.get().map(|e| view! { <p class="text-sm text-delayed">{e}</p> })}
                <button class="btn-primary w-full" disabled=busy>{move || if busy.get() { "Creating…" } else { "Create project" }}</button>
            </form>
        </Modal>
    }
}
