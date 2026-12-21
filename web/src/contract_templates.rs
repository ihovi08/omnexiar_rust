//! Contracts, part 2b: Templates and the clause library (src/app/(app)/contracts/templates/page.tsx,
//! components/contracts/TemplatesClient.tsx, SimplePagePreview.tsx). Figma: Contract templates 2074:4856.
//! Owners only. Not here: the phone layouts (phones get the same cards stacked) and uploading a template's logo or page
//! template (part 3, with the PDF tools).
use super::*;
use super::editor::RichText;
use crate::contract_text::{self as ct, Block};

mod ic {
    pub const UPLOAD: &str = r#"<path d="M12 3v12"/><path d="m17 8-5-5-5 5"/><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/>"#;
    pub const SEND: &str = r#"<path d="M14.536 21.686a.5.5 0 0 0 .937-.024l6.5-19a.496.496 0 0 0-.635-.635l-19 6.5a.5.5 0 0 0-.024.937l7.93 3.18a2 2 0 0 1 1.112 1.11z"/><path d="m21.854 2.147-10.94 10.939"/>"#;
}

const LEGAL_NAME: &str = "ROMBI PIXEL LTD";
const LEGAL_NUMBER: &str = "15947340";
const LEGAL_ADDRESS_1: &str = "Suite A, 82 James Carter Road";

/// The page's data, so an action can reload it before opening what it made.
#[derive(Clone, Copy)]
struct TplData(RwSignal<Option<Value>>);

thread_local! {
    /// Branding saved since the page data was loaded, by template id. Saving branding doesn't reload the page (that
    /// would drop unsaved template text); a reload brings the server's copy and clears this.
    static SAVED_BRANDING: std::cell::RefCell<std::collections::HashMap<String, Value>> = Default::default();
}

async fn refetch(data: RwSignal<Option<Value>>, t: ui::Toasts) {
    match api::get::<Value>("/api/contract-templates").await {
        Ok(v) => { SAVED_BRANDING.with(|m| m.borrow_mut().clear()); data.try_set(Some(v)); }
        Err(e) => if !e.signed_out() { t.error(e.error) },
    }
}

#[component]
pub fn TemplatesPage() -> impl IntoView {
    let query = use_query_map();
    let data = RwSignal::new(None::<Value>);
    let t = ui::toasts();
    provide_context(TplData(data));
    let reload = Callback::new(move |_| spawn_local(refetch(data, t)));
    reload.run(());
    let view_q = Memo::new(move |_| query.with(|q| q.get("view")).filter(|v| v == "clauses").map(|_| "clauses").unwrap_or("templates"));
    let t_q = Memo::new(move |_| query.with(|q| q.get("t")));
    let edit_q = Memo::new(move |_| query.with(|q| q.get("edit")).as_deref() == Some("1"));
    view! {
        // While loading: a placeholder in the shape of what comes.
        {move || data.get().is_none().then(|| view! { <crate::ui::SkelPage kind="list" /> })}
        {move || data.get().map(|d| {
            if b(&d, "noAccess") {
                let admin = d["admin"].as_str().unwrap_or("an owner").to_string();
                return view! {
                    <div class="page space-y-8">
                        <h1 class="h1">"Templates"</h1>
                        <div class="card px-6 pt-9 pb-6 flex flex-col items-center gap-2.5 text-center">
                            <Svg html=lucide(lucide::LOCK, "size-7 text-subtle") />
                            <p class="text-base font-semibold leading-[1.4] text-fg">"You don’t have access to Templates"</p>
                            <p class="text-xs leading-[1.5] text-muted max-w-md">{format!("Templates are for owners. Ask {admin} if you need a contract sent.")}</p>
                            <A href="/contracts" attr:class="btn-secondary btn-sm">"Back to contracts"</A>
                        </div>
                    </div>
                }.into_any();
            }
            page_view(d, view_q, t_q, edit_q, reload).into_any()
        })}
    }
}

fn page_view(d: Value, view_q: Memo<&'static str>, t_q: Memo<Option<String>>, edit_q: Memo<bool>, reload: Callback<()>) -> impl IntoView {
    let t = ui::toasts();
    let navigate = use_navigate();
    let templates = arr(&d, "templates");
    let clauses = arr(&d, "clauses");
    let brand = d["previewBrand"].clone();
    let selected = {
        let ts = templates.clone();
        Memo::new(move |_| { let id = t_q.get(); ts.iter().find(|x| Some(s(x, "id")) == id).or(ts.first()).cloned() })
    };
    let pending = RwSignal::new(false);
    let nav = navigate.clone();
    let new_template = move |_| {
        if pending.get_untracked() { return; }
        pending.set(true);
        let nav = nav.clone();
        let data = use_context::<TplData>().unwrap().0;
        spawn_local(async move {
            let r = call(t, "/api/contract-templates/new".into(), json!({})).await;
            if let Some(r) = r { refetch(data, t).await; nav(&format!("/contracts/templates?t={}&edit=1", s(&r, "id")), Default::default()); }
            pending.try_set(false);
        });
    };
    let (tl, cl) = (templates.clone(), clauses.clone());
    view! {
        <div class="page space-y-8">
            <div class="flex flex-wrap lg:flex-nowrap items-start gap-4">
                <div class="mr-auto min-w-0 lg:flex-1">
                    <h1 class="h1">"Templates"</h1>
                    <p class="text-sm leading-[1.5] text-muted mt-1 max-w-[582px]">"Reusable contracts with variables and legal-approved clauses. Owners create and publish templates."</p>
                </div>
                <div class="flex items-center gap-3 shrink-0">
                    <button class="btn-primary btn-sm" on:click=new_template disabled=move || pending.get()>"New template"</button>
                    <nav aria-label="Templates sections" class="seg">
                        <A href=move || selected.get().map(|x| format!("/contracts/templates?t={}", s(&x, "id"))).unwrap_or("/contracts/templates".into())
                            attr:aria-current=move || (view_q.get() == "templates").then_some("page")
                            attr:class=move || if view_q.get() == "templates" { "seg-item whitespace-nowrap seg-on" } else { "seg-item whitespace-nowrap" }>"Templates"</A>
                        <A href="/contracts/templates?view=clauses" attr:aria-current=move || (view_q.get() == "clauses").then_some("page")
                            attr:class=move || if view_q.get() == "clauses" { "seg-item whitespace-nowrap seg-on" } else { "seg-item whitespace-nowrap" }>"Clause library"</A>
                    </nav>
                </div>
            </div>
            {move || if view_q.get() == "clauses" {
                clause_library(cl.clone(), tl.clone(), reload).into_any()
            } else {
                let (tl, cl, brand) = (tl.clone(), clauses.clone(), brand.clone());
                view! {
                    <div class="flex flex-col lg:flex-row gap-4 items-start">
                        {template_list(tl, selected)}
                        {move || match selected.get() {
                            Some(x) => template_card(x, cl.clone(), edit_q.get_untracked(), brand.clone(), reload).into_any(),
                            None => view! { <div class="card flex-1 p-10 text-center text-sm text-muted">"No templates yet. Create one with "<strong class="text-fg">"New template"</strong>"."</div> }.into_any(),
                        }}
                        <div class="w-full lg:w-[340px] shrink-0 flex flex-col gap-4">
                            {clause_panel(clauses.clone(), selected, reload)}
                            {move || selected.get().map(template_branding)}
                        </div>
                    </div>
                }.into_any()
            }}
        </div>
    }
}

fn template_list(templates: Vec<Value>, selected: Memo<Option<Value>>) -> impl IntoView {
    view! {
        <nav aria-label="Templates" class="w-full lg:w-[280px] shrink-0 flex flex-col gap-2">
            {templates.into_iter().map(|x| {
                let id = s(&x, "id");
                let id2 = id.clone();
                let active = move || selected.get().map(|v| s(&v, "id")) == Some(id2.clone());
                let active2 = active.clone();
                let used = n(&x, "usedCount");
                let sub = format!("{} · v{} · {}", if b(&x, "isDefault") { "Default for new contracts".to_string() } else { format!("Used {used} {}", if used == 1 { "time" } else { "times" }) }, n(&x, "version"), s(&x, "updatedAt"));
                view! {
                    <A href=format!("/contracts/templates?t={id}") attr:aria-current=move || active().then_some("page")
                        attr:class=move || format!("rounded-lg border px-3.5 py-3 flex flex-col gap-1 transition-colors {}", if active2() { "selected" } else { "border-line bg-surface hover:bg-surface-2" })>
                        <span class="flex items-center gap-2">
                            <span class="flex-1 min-w-0 text-sm leading-[1.5] font-semibold text-fg">{s(&x, "name")}</span>
                            {(s(&x, "status") == "DRAFT").then(|| view! { <span class="tag-new text-xs py-0">"Draft"</span> })}
                            {b(&x, "isDefault").then(|| view! { <span class="tag-progress text-xs py-0">"Default"</span> })}
                        </span>
                        <span class="text-xs leading-[1.5] text-muted">{sub}</span>
                    </A>
                }
            }).collect_view()}
        </nav>
    }
}

/// {{variables}} inside a piece of text, shown as chips.
fn with_vars(text: &str) -> AnyView {
    let mut parts: Vec<AnyView> = vec![];
    let mut last = 0;
    for (start, end, name) in ct::var_matches(text) {
        if start > last { parts.push(text[last..start].to_string().into_any()); }
        parts.push(view! { <span class="inline-block rounded bg-brand-subtle px-1.5 py-px text-xs leading-[1.3] font-medium text-brand-soft align-[1px] mx-0.5">{format!("{{{{{name}}}}}")}</span> }.into_any());
        last = end;
    }
    if last < text.len() { parts.push(text[last..].to_string().into_any()); }
    parts.into_iter().collect_view().into_any()
}

/// One line of template rich text: bold / italic / underline, list items, {{variables}} as chips.
fn var_line(text: &str, class: &str) -> impl IntoView {
    let list = {
        let digits = text.chars().take_while(|c| c.is_ascii_digit()).count();
        if text.starts_with("- ") { Some("- ".to_string()) } else if (1..=3).contains(&digits) && text[digits..].starts_with(". ") { Some(text[..digits + 2].to_string()) } else { None }
    };
    let rest = list.as_ref().map(|l| &text[l.len()..]).unwrap_or(text);
    let body: Vec<AnyView> = ct::parse_inline(rest).into_iter().map(|sp| {
        let mut v = with_vars(&sp.text);
        if sp.u { v = view! { <u class="underline-offset-2">{v}</u> }.into_any(); }
        if sp.i { v = view! { <em>{v}</em> }.into_any(); }
        if sp.b { v = view! { <strong class="font-semibold text-fg">{v}</strong> }.into_any(); }
        v
    }).collect();
    let cls = format!("text-sm leading-[1.7] text-muted {}{class}", if list.is_some() { "flex gap-2 pl-1 " } else { "" });
    match list {
        Some(l) => view! { <p class=cls><span aria-hidden="true" class="text-subtle shrink-0">{if l.starts_with('-') { "•".to_string() } else { l.trim().to_string() }}</span><span>{body}</span></p> }.into_any(),
        None => view! { <p class=cls>{body}</p> }.into_any(),
    }
}
fn var_text(text: &str, class: &'static str) -> impl IntoView {
    text.split('\n').filter(|l| !l.trim().is_empty()).map(|l| var_line(l, class)).collect_view()
}

fn kind_picker(value: RwSignal<String>, labelled_by: &'static str) -> impl IntoView {
    view! {
        <div role="radiogroup" aria-labelledby=labelled_by class="seg self-start w-fit overflow-x-auto">
            {ct::KINDS.iter().map(|k| {
                let k = *k;
                view! {
                    <button type="button" role="radio" aria-checked=move || (value.get() == k).to_string() on:click=move |_| value.set(k.to_string())
                        class=move || if value.get() == k { "seg-item seg-on" } else { "seg-item" }>{ct::kind_label(k)}</button>
                }
            }).collect_view()}
        </div>
    }
}

fn menu_item(icon: &'static str, label: &'static str, danger: bool, on: impl Fn() + 'static) -> impl IntoView {
    let cls = if danger { "w-full h-11 flex items-center gap-3 px-2 rounded text-xs text-left hover:bg-surface text-delayed" } else { "w-full h-11 flex items-center gap-3 px-2 rounded text-xs text-left hover:bg-surface text-fg" };
    view! { <button role="menuitem" class=cls on:click=move |_| on()><Svg html=lucide(icon, "size-4") />{label}</button> }
}

fn template_card(tv: Value, clauses: Vec<Value>, start_editing: bool, brand: Value, reload: Callback<()>) -> impl IntoView {
    let t = ui::toasts();
    let navigate = use_navigate();
    let id = s(&tv, "id");
    let tname = s(&tv, "name");
    let tbody = s(&tv, "body");
    let published = s(&tv, "status") == "PUBLISHED";
    let is_default = b(&tv, "isDefault");
    let simple = tv["layout"].as_str() == Some("SIMPLE");
    let tkind = tv["kind"].as_str().map(String::from);
    let editing = RwSignal::new(start_editing);
    let name = RwSignal::new(tname.clone());
    let body = RwSignal::new(tbody.clone());
    let kind = RwSignal::new(tkind.clone().unwrap_or("FIXED".into()));
    let menu = RwSignal::new(false);
    let pending = RwSignal::new(false);
    let ask_unpublish = RwSignal::new(false);
    let ids: Vec<String> = tv["clauseIds"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    let in_template: Vec<Value> = ids.iter().filter_map(|i| clauses.iter().find(|c| s(c, "id") == *i).cloned()).collect();
    let mut all_text = vec![tname.clone(), tbody.clone()];
    all_text.extend(in_template.iter().map(|c| s(c, "body")));
    let vars = ct::template_variables(&all_text.join("\n")).len();
    let n_clauses = in_template.len();

    // POST an action on this template; then reload (or go where `after` says).
    let act = {
        let id = id.clone();
        let data = use_context::<TplData>().unwrap().0;
        move |path: &'static str, body_json: Value, ok: Option<String>, after: Option<String>| {
            let id = id.clone();
            let nav = navigate.clone();
            pending.set(true);
            spawn_local(async move {
                let r = call(t, format!("/api/contract-templates/{id}/{path}"), body_json).await;
                if let Some(r) = r {
                    if let Some(m) = ok { t.success(m); }
                    // Reload first, so the page opens what was made (not the first template) in edit mode.
                    refetch(data, t).await;
                    if let Some(a) = after { nav(&a.replace("{new}", &s(&r, "id")), Default::default()); }
                }
                pending.try_set(false);
            });
        }
    };
    let act = StoredValue::new(act);
    let run = move |path: &'static str, body_json: Value, ok: Option<String>, after: Option<String>| act.with_value(|f| f(path, body_json, ok, after));

    let save = {
        let id = id.clone();
        move |_| {
            if pending.get_untracked() { return; }
            pending.set(true);
            let id = id.clone();
            let nav = use_navigate();
            spawn_local(async move {
                let r = call(t, "/api/contract-templates/save".into(), json!({ "id": id, "name": name.get_untracked(), "body": body.get_untracked(), "kind": kind.get_untracked() })).await;
                pending.try_set(false);
                if r.is_some() {
                    editing.try_set(false);
                    t.success("Template saved");
                    nav(&format!("/contracts/templates?t={id}"), leptos_router::NavigateOptions { replace: true, ..Default::default() });
                    reload.run(());
                }
            });
        }
    };
    let remove = {
        let (id, tname) = (id.clone(), tname.clone());
        move || {
            menu.set(false);
            let (id, tname) = (id.clone(), tname.clone());
            let nav = use_navigate();
            pending.set(true);
            spawn_local(async move {
                let r = call(t, format!("/api/contract-templates/{id}/delete"), json!({})).await;
                pending.try_set(false);
                if r.is_none() { return; }
                nav("/contracts/templates", Default::default());
                reload.run(());
                let nav2 = nav.clone();
                t.action(format!("“{tname}” deleted"), "Undo", true, move || {
                    let (id, nav) = (id.clone(), nav2.clone());
                    spawn_local(async move {
                        if call(t, format!("/api/contract-templates/{id}/restore"), json!({})).await.is_some() {
                            nav(&format!("/contracts/templates?t={id}"), Default::default());
                            reload.run(());
                        }
                    });
                });
            });
        }
    };
    let remove = StoredValue::new(remove);
    let publish = move || {
        menu.set(false);
        if published { ask_unpublish.set(true); } else { run("publish", json!({}), Some("Template published".into()), None); }
    };
    let (vt, sb) = (tname.clone(), tbody.clone());
    let blocks = Memo::new(move |_| ct::preview_blocks(&if editing.get() { body.get() } else { sb.clone() }));
    let shown_title = move || blocks.get().0.unwrap_or_else(|| if editing.get() { name.get() } else { vt.clone() });
    let use_href = format!("/contracts/new?template={id}");
    let bulk_href = format!("/contracts/bulk?template={id}");
    let in_tpl = in_template.clone();
    let id_rm = id.clone();
    let preview_body = tbody.clone();
    let (e_name, e_body, e_kind) = (tname.clone(), tbody.clone(), tkind.clone());
    view! {
        <section aria-label=tname.clone() class="card flex-1 min-w-0 w-full p-6 flex flex-col gap-4">
            <div class="flex flex-wrap items-center gap-2">
                <div class="flex-1 min-w-0">
                    <h2 class="text-base leading-[1.4] font-semibold text-fg">{tname.clone()}</h2>
                    <p class="text-xs leading-[1.5] text-muted">{format!("v{} · {} · {vars} variable{} · {n_clauses} clause{}", n(&tv, "version"),
                        if published { format!("published by {}", tv["publishedBy"].as_str().unwrap_or("an owner")) } else { format!("draft by {}", tv["updatedBy"].as_str().unwrap_or("you")) },
                        if vars == 1 { "" } else { "s" }, if n_clauses == 1 { "" } else { "s" })}</p>
                </div>
                {if published { view! { <span class="tag-done text-xs font-medium leading-[1.3]">"Published"</span> }.into_any() } else { view! { <span class="tag-new text-xs font-medium leading-[1.3]">"Draft"</span> }.into_any() }}
                {is_default.then(|| view! { <span class="tag-progress text-xs font-medium leading-[1.3]">"Default"</span> })}
                {tkind.as_deref().map(|k| view! { <span class="tag-neutral text-xs font-medium leading-[1.3]">{ct::kind_label(k)}</span> })}
                {move || (!editing.get()).then(|| {
                    let use_href = use_href.clone();
                    let bulk_href = bulk_href.clone();
                    view! {
                        {if published { view! { <A href=use_href attr:class="btn-primary btn-sm">"Use template"</A> }.into_any() }
                         else { view! { <button class="btn-primary btn-sm" on:click=move |_| publish() disabled=move || pending.get()>"Publish"</button> }.into_any() }}
                        <div class="relative">
                            <button class="size-control grid place-items-center rounded-full border border-line hover:bg-surface-2" aria-label="Template actions" aria-haspopup="menu"
                                aria-expanded=move || menu.get().to_string() on:click=move |_| menu.update(|m| *m = !*m)>
                                <Svg html=lucide(lucide::ELLIPSIS, "size-4") />
                            </button>
                            {move || menu.get().then(|| {
                                let bulk_href = bulk_href.clone();
                                let nav = use_navigate();
                                view! {
                                    <div class="fixed inset-0 z-30" on:click=move |_| menu.set(false)></div>
                                    <div role="menu" aria-label="Template actions" on:keydown=move |e| if e.key() == "Escape" { menu.set(false) }
                                        class="absolute right-0 top-[calc(100%+8px)] z-40 w-52 rounded-xl border border-line-strong bg-surface-2 p-2 shadow-[0_12px_32px_-4px_rgba(0,0,0,0.45)]">
                                        {menu_item(lucide::PENCIL, "Edit", false, move || { menu.set(false); editing.set(true); })}
                                        {menu_item(lucide::COPY, "Duplicate", false, move || { menu.set(false); run("duplicate", json!({}), None, Some("/contracts/templates?t={new}&edit=1".into())); })}
                                        {published.then(|| { let h = bulk_href.clone(); let nav = nav.clone(); menu_item(ic::SEND, "Bulk send", false, move || { menu.set(false); nav(&h, Default::default()); }) })}
                                        {menu_item(ic::UPLOAD, if published { "Unpublish" } else { "Publish" }, false, publish)}
                                        {menu_item(lucide::TRASH, "Delete", true, move || remove.with_value(|f| f()))}
                                    </div>
                                }
                            })}
                        </div>
                    }
                })}
            </div>

            {move || editing.get().then(|| {
                let (tn, tb, tk) = (e_name.clone(), e_body.clone(), e_kind.clone());
                let save = save.clone();
                view! {
                    <div class="space-y-3">
                        <div><label class="label" for="tpl-name">"Template name"</label>
                            <input id="tpl-name" class="input" maxlength="120" prop:value=move || name.get() on:input=move |e| name.set(event_target_value(&e)) /></div>
                        <div class="flex flex-col">
                            <span class="label" id="tpl-kind">"Contract type"</span>
                            {kind_picker(kind, "tpl-kind")}
                            <p class="text-xs leading-[1.5] text-muted mt-1.5">"New contracts from this template start with this type. The schedule comes from the contract’s terms."</p>
                        </div>
                        <div>
                            <span class="label">"Template text"</span>
                            <RichText value=body label="Template text" placeholder="" id="tpl-body" min_height=300 />
                            <p class="text-xs leading-[1.5] text-muted mt-1.5">"Heading becomes the contract title; each Subheading becomes an editable section. Type "
                                <code class="text-brand-soft">"{{client.name}}"</code>" for values filled in when the contract is sent. Automatic: {{signer.name}}, {{signer.email}}, {{today}}, {{company.name}}."</p>
                        </div>
                        <div class="flex items-center gap-3">
                            <button class="btn-primary btn-sm" on:click=save disabled=move || pending.get()>{move || if pending.get() { "Saving…" } else { "Save template" }}</button>
                            <button class="btn-ghost btn-sm" on:click=move |_| { editing.set(false); name.set(tn.clone()); body.set(tb.clone()); kind.set(tk.clone().unwrap_or("FIXED".into())); }>"Cancel"</button>
                        </div>
                    </div>
                }
            })}

            {move || (simple && !editing.get()).then(|| view! {
                <div class="rounded-lg bg-surface-2 p-6 sm:px-10 sm:py-7">{simple_preview(&preview_body, &brand)}</div>
            })}
            <label class="flex items-center gap-3 min-h-11 text-xs leading-[1.5] text-muted cursor-pointer">
                <span class="flex-1">"Default for new contracts"</span>
                <button type="button" role="switch" aria-checked=is_default.to_string() aria-label="Default for new contracts"
                    disabled=move || pending.get() || (!published && !is_default)
                    on:click=move |_| run("default", json!({ "on": !is_default }), Some(if !is_default { format!("New contracts start from “{}”", s(&tv, "name")) } else { "No default template".into() }), None)
                    class=format!("relative shrink-0 rounded-full transition-colors duration-300 h-5 w-9 disabled:opacity-40 {}", if is_default { "bg-brand" } else { "bg-line-strong" })>
                    <span class=format!("absolute top-0.5 rounded-full bg-white shadow transition-[left] duration-300 size-4 {}", if is_default { "left-[18px]" } else { "left-0.5" })></span>
                </button>
            </label>
            {simple.then(|| view! { <p class="text-xs leading-[1.5] text-muted">"Plain, one-column A4 with numbered clauses and a signature page. It takes the logo, colours and legal footer from the contract’s trading name: Rombi Pixel or Fintech Den. With none set, it uses Omnexiar."</p> })}

            <div class=move || if simple && !editing.get() { "hidden" } else { "rounded-lg bg-surface-2 px-8 py-7 flex flex-col gap-3.5" }>
                <p class="text-xl leading-[1.3] font-semibold text-fg">{shown_title}</p>
                {move || blocks.get().1.iter().map(|l| var_line(l, "")).collect_view()}
                {in_tpl.iter().map(|c| {
                    let (cid, ctitle, tid) = (s(c, "id"), s(c, "title"), id_rm.clone());
                    view! {
                        <div class="group rounded-lg border border-line-strong bg-surface px-3.5 py-3 flex flex-col gap-1.5">
                            <div class="flex items-center gap-2">
                                <Svg html=lucide(lucide::LOCK, "size-3 text-muted shrink-0") />
                                <p class="flex-1 min-w-0 text-xs leading-[1.3] font-medium text-fg">{ctitle.clone()}</p>
                                <span class="tag-new text-xs font-medium leading-[1.3]">"Legal-approved · locked"</span>
                                <button class="size-11 grid place-items-center rounded-full text-muted hover:text-fg hover:bg-surface-2 opacity-0 group-hover:opacity-100 focus:opacity-100"
                                    aria-label=format!("Remove “{ctitle}” from this template") disabled=move || pending.get()
                                    on:click=move |_| { let _ = &tid; run("clauses/remove", json!({ "clauseId": cid.clone() }), None, None) }>
                                    <Svg html=lucide(lucide::X, "size-3.5") />
                                </button>
                            </div>
                            {var_text(&s(c, "body"), "text-xs leading-[1.5]")}
                        </div>
                    }
                }).collect_view()}
                {move || blocks.get().2.into_iter().map(|(title, lines)| view! {
                    <div class="rounded-lg border border-dashed border-line bg-surface px-3.5 py-3 flex flex-col gap-1.5">
                        <div class="flex items-center gap-2">
                            <Svg html=lucide(lucide::PENCIL, "size-3 text-muted shrink-0") />
                            <p class="flex-1 min-w-0 text-xs leading-[1.3] font-medium text-fg">{title}</p>
                            <span class="tag-new text-xs font-medium leading-[1.3]">"Editable"</span>
                        </div>
                        {lines.iter().map(|l| var_line(l, "text-xs leading-[1.5]")).collect_view()}
                    </div>
                }).collect_view()}
            </div>
        </section>
        {move || ask_unpublish.get().then(|| view! {
            <Confirm title="Unpublish this template?" body="People won’t be able to use it until an owner publishes it again." confirm_label="Unpublish"
                on_confirm=Callback::new(move |_| { ask_unpublish.set(false); run("unpublish", json!({}), None, None); }) on_cancel=Callback::new(move |_| ask_unpublish.set(false)) />
        })}
    }
}

/// A4 thumbnail of the Simple agreement's page 1, in the trading name's style (same rules as the PDF).
fn simple_preview(body: &str, brand: &Value) -> impl IntoView {
    let blocks = ct::parse_rich_text(body);
    let title = match blocks.first() { Some(Block::H1(sp)) => ct::span_text(sp), _ => "Agreement".to_string() };
    let mut clauses: Vec<(String, String)> = vec![];
    for b in &blocks {
        match b {
            Block::H2(sp) => {
                let raw = ct::span_text(sp);
                let digits = raw.trim_start().chars().take_while(|c| c.is_ascii_digit()).count();
                let t = { let r = raw.trim_start(); if (1..=3).contains(&digits) && r[digits..].starts_with(['.', ')']) { r[digits + 1..].trim_start().to_string() } else { raw.clone() } };
                if t.to_lowercase().starts_with("schedule") { break; }
                clauses.push((t, String::new()));
            }
            Block::P(sp) => if let Some(c) = clauses.last_mut() { c.1.push_str(&ct::span_text(sp)); c.1.push(' '); },
            _ => {}
        }
    }
    let k = &brand["colors"];
    let col = |n: &str| k[n].as_str().unwrap_or("#000").to_string();
    let bname = s(brand, "name");
    let src = if brand["id"].is_null() { Some("/brand/omnexiar-lockup-ink.svg".to_string()) }
        else if bname.to_lowercase().starts_with("fintech den") { Some("/brand/trading/fintechden.svg".into()) }
        else if bname.to_lowercase().starts_with("rombi pixel") { Some("/brand/trading/rombipixel.svg".into()) }
        else { brand["logoVersion"].as_str().map(|v| format!("/api/brand/{}/logo?v={v}", s(brand, "id"))) };
    let provider: Vec<String> = if s(brand, "kind") == "TRADING" { vec![bname.clone(), format!("A trading name of {LEGAL_NAME}"), format!("Co. No. {LEGAL_NUMBER} · {LEGAL_ADDRESS_1}")] }
        else { vec![if brand["id"].is_null() { format!("{LEGAL_NAME}.") } else { bname.clone() }, format!("Co. No. {LEGAL_NUMBER}"), LEGAL_ADDRESS_1.to_string()] };
    let today = js_sys::Date::new_0();
    let dated = format!("{} {} {}", today.get_date(), ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"][today.get_month() as usize], today.get_full_year());
    let (navy, accent) = (col("navy"), col("brand"));
    let panels = [("Provider", provider), ("Client", vec!["Client name".into(), "Represented by the signer".into(), "signer@client.com".into()])];
    view! {
        <div class="mx-auto w-full max-w-[414px]" style="container-type: inline-size" role="img" aria-label=format!("Page 1 of {title}, in the {bname} style")>
            <div class="aspect-[210/297] w-full bg-white font-outfit overflow-hidden flex flex-col" style=format!("padding: 7.5cqw; color: {}; font-size: 1.4cqw", col("body"))>
                <div class="flex items-start justify-between">
                    {match src { Some(src) => view! { <img src=src alt="" class="h-[3.2cqw] w-auto" /> }.into_any(),
                        None => view! { <span class="font-bold" style=format!("color: {navy}; font-size: 2.4cqw")>{bname.clone()}</span> }.into_any() }}
                    <span class="text-right leading-[1.4]" style="font-size: 1.4cqw"><span class="block font-semibold" style=format!("color: {navy}")>{title.clone()}</span>"Ref. CT-2026-014"</span>
                </div>
                <p class="font-bold leading-[1.2] mt-[6cqw]" style=format!("color: {navy}; font-size: 4.2cqw")>{title.clone()}</p>
                <p class="mt-[1cqw]" style="font-size: 1.5cqw">{format!("Dated {dated}")}</p>
                <div class="grid grid-cols-2 gap-[4cqw] mt-[4cqw]" style="font-size: 1.3cqw">
                    {panels.into_iter().map(|(label, lines)| view! {
                        <div class="rounded-[1cqw] p-[2.2cqw] leading-[1.6]" style=format!("background: {}", col("soft"))>
                            <p style="font-size: 1.2cqw">{label}</p>
                            <p class="font-semibold" style=format!("color: {navy}; font-size: 1.8cqw")>{lines[0].clone()}</p>
                            {lines[1..].iter().map(|l| view! { <p>{l.clone()}</p> }).collect_view()}
                        </div>
                    }).collect_view()}
                </div>
                <div class="flex flex-col gap-[2.4cqw] mt-[5cqw]" style="font-size: 1.35cqw">
                    {clauses.into_iter().take(8).enumerate().map(|(i, (t, x))| view! {
                        <div class="grid grid-cols-[5cqw_1fr] leading-[1.6]">
                            <span class="font-semibold" style=format!("color: {accent}")>{format!("{:02}", i + 1)}</span>
                            <span><span class="block font-semibold" style=format!("color: {navy}; font-size: 1.6cqw")>{t}</span>{x.trim().to_string()}</span>
                        </div>
                    }).collect_view()}
                </div>
                <div class="mt-auto flex justify-between gap-[4cqw]" style="font-size: 1.1cqw">
                    <span class="truncate">{s(brand, "legalFooter")}</span><span class="shrink-0">"Page 1 of 2"</span>
                </div>
            </div>
        </div>
    }
}

/// The template's logo and page template (TemplateBranding): saved straight away; locked for every contract made from it.
fn template_branding(tv: Value) -> impl IntoView {
    let id = s(&tv, "id");
    let value = RwSignal::new(SAVED_BRANDING.with(|m| m.borrow().get(&id).cloned()).unwrap_or_else(|| tv["branding"].clone()));
    let busy = RwSignal::new(false);
    let id2 = id.clone();
    let keep = Callback::new(move |v: Value| SAVED_BRANDING.with(|m| { m.borrow_mut().insert(id2.clone(), v); }));
    let change = super::branding::save_now(value, busy, format!("/api/contract-templates/{id}/branding"), "Template branding saved", Some(keep));
    view! {
        <section class="card p-5 flex flex-col gap-4" aria-labelledby="tpl-branding-title">
            <div>
                <h2 id="tpl-branding-title" class="text-base leading-[1.4] font-semibold">"Branding"</h2>
                <p class="text-xs leading-[1.5] text-muted">"Shown on every page of the PDF and on the signing page."</p>
            </div>
            {super::branding::brand_rows(value, change, false, busy.into(), true, false, None)}
            <p class="text-xs leading-[1.5] text-muted">"Every contract made from this template uses this logo and page template. Senders can’t change them."</p>
        </section>
    }
}

fn clause_panel(clauses: Vec<Value>, template: Memo<Option<Value>>, reload: Callback<()>) -> impl IntoView {
    let t = ui::toasts();
    let q = RwSignal::new(String::new());
    let cat = RwSignal::new("All".to_string());
    let pending = RwSignal::new(false);
    let mut cats = vec!["All".to_string()];
    cats.extend(ct::CLAUSE_CATEGORIES.iter().filter(|c| clauses.iter().any(|x| s(x, "category") == **c)).map(|c| c.to_string()));
    let total = clauses.len();
    let insert = move |cid: String, title: String| {
        let Some(tpl) = template.get_untracked() else { return };
        pending.set(true);
        spawn_local(async move {
            let r = call(t, format!("/api/contract-templates/{}/clauses/insert", s(&tpl, "id")), json!({ "clauseId": cid })).await;
            pending.try_set(false);
            if r.is_some() { t.success(format!("Inserted “{title}”")); reload.run(()); }
        });
    };
    view! {
        <aside aria-label="Clause library" class="card w-full p-6 flex flex-col gap-4">
            <div>
                <h2 class="text-base leading-[1.4] font-semibold">"Clause library"</h2>
                <p class="text-xs leading-[1.5] text-muted">{format!("{total} clause{} · reviewed by legal", if total == 1 { "" } else { "s" })}</p>
            </div>
            <div class="relative">
                <Svg html=lucide(lucide::SEARCH, "size-4 text-muted absolute left-4 top-1/2 -translate-y-1/2") />
                <input class="input pl-10" placeholder="Search clauses" aria-label="Search clauses" prop:value=move || q.get() on:input=move |e| q.set(event_target_value(&e)) />
            </div>
            <div class="flex flex-wrap gap-1.5" role="group" aria-label="Filter by category">
                {cats.into_iter().map(|c| {
                    let (c1, c2, c3) = (c.clone(), c.clone(), c.clone());
                    view! {
                        <button aria-pressed=move || (cat.get() == c1).to_string() on:click=move |_| cat.set(c2.clone())
                            class=move || format!("rounded-full px-2 py-0.5 text-xs leading-[1.3] font-medium {}", if cat.get() == c3 { "bg-progress-bg text-brand-soft" } else { "bg-new-bg text-status-new hover:bg-line-strong" })>{c}</button>
                    }
                }).collect_view()}
            </div>
            {move || {
                let qq = q.get().trim().to_lowercase();
                let cc = cat.get();
                let added: Vec<String> = template.get().map(|x| x["clauseIds"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default()).unwrap_or_default();
                let has_tpl = template.get().is_some();
                let shown: Vec<Value> = clauses.iter().filter(|c| (cc == "All" || s(c, "category") == cc) && (qq.is_empty() || format!("{} {}", s(c, "title"), s(c, "body")).to_lowercase().contains(&qq))).cloned().collect();
                if shown.is_empty() { return view! { <p class="text-xs text-muted text-center py-4">"No clauses match."</p> }.into_any(); }
                shown.into_iter().map(|c| {
                    let is_added = added.contains(&s(&c, "id"));
                    let (cid, title) = (s(&c, "id"), s(&c, "title"));
                    view! {
                        <div class="rounded-lg bg-surface-2 px-3 py-2.5 flex items-center gap-2.5">
                            <div class="flex-1 min-w-0 text-xs leading-[1.5]">
                                <p class="text-fg">{s(&c, "title")}</p>
                                <p class="text-muted">{format!("{} · v{}", s(&c, "category"), n(&c, "version"))}</p>
                            </div>
                            <button class="h-control px-4 rounded-full text-xs font-medium text-brand-soft hover:bg-surface disabled:text-muted disabled:hover:bg-transparent"
                                aria-label=format!("{} “{}”", if is_added { "Added" } else { "Insert" }, s(&c, "title"))
                                disabled=move || !has_tpl || is_added || pending.get() on:click=move |_| insert(cid.clone(), title.clone())>{if is_added { "Added" } else { "Insert" }}</button>
                        </div>
                    }
                }).collect_view().into_any()
            }}
        </aside>
    }
}

fn clause_library(clauses: Vec<Value>, templates: Vec<Value>, reload: Callback<()>) -> impl IntoView {
    let t = ui::toasts();
    let edit = RwSignal::new(None::<Value>);
    let title = RwSignal::new(String::new());
    let category = RwSignal::new("Other".to_string());
    let body = RwSignal::new(String::new());
    let pending = RwSignal::new(false);
    let usage = move |id: &str| templates.iter().filter(|x| x["clauseIds"].as_array().is_some_and(|a| a.iter().any(|v| v.as_str() == Some(id)))).count();
    let clear = move || { edit.set(None); title.set(String::new()); category.set("Other".into()); body.set(String::new()); };
    let submit = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        if body.get_untracked().trim().is_empty() { t.error("Add the clause text"); return; }
        let id = edit.get_untracked().map(|c| s(&c, "id"));
        let updating = id.is_some();
        pending.set(true);
        spawn_local(async move {
            let r = call(t, "/api/contract-clauses/save".into(), json!({ "id": id, "title": title.get_untracked(), "category": category.get_untracked(), "body": body.get_untracked() })).await;
            pending.try_set(false);
            if r.is_some() { t.success(if updating { "Clause updated" } else { "Clause added" }); clear(); reload.run(()); }
        });
    };
    let archive = move |_| {
        let Some(c) = edit.get_untracked() else { return };
        pending.set(true);
        spawn_local(async move {
            let r = call(t, format!("/api/contract-clauses/{}/archive", s(&c, "id")), json!({})).await;
            pending.try_set(false);
            if r.is_some() { clear(); reload.run(()); t.info("Clause archived"); }
        });
    };
    let total = clauses.len();
    view! {
        <div class="flex flex-col lg:flex-row gap-4 items-start">
            <div class="card flex-1 min-w-0 w-full p-6 flex flex-col gap-3">
                <div>
                    <h2 class="text-base leading-[1.4] font-semibold">"Clause library"</h2>
                    <p class="text-xs leading-[1.5] text-muted">{format!("{total} legal-approved clauses. Clauses are locked inside templates — change them here and every template picks up the new version.")}</p>
                </div>
                {clauses.into_iter().map(|c| {
                    let used = usage(&s(&c, "id"));
                    let c2 = c.clone();
                    view! {
                        <div class="rounded-lg border border-line-strong bg-surface-2 px-3.5 py-3 flex flex-col gap-1.5">
                            <div class="flex items-center gap-2">
                                <Svg html=lucide(lucide::LOCK, "size-3 text-muted") />
                                <p class="flex-1 text-xs leading-[1.3] font-medium">{s(&c, "title")}</p>
                                <span class="tag-new text-xs">{format!("{} · v{}", s(&c, "category"), n(&c, "version"))}</span>
                                <button class="h-control px-3 rounded-full text-xs font-medium text-brand-soft hover:bg-surface" aria-label=format!("Edit “{}”", s(&c, "title"))
                                    on:click=move |_| { title.set(s(&c2, "title")); category.set(s(&c2, "category")); body.set(s(&c2, "body")); edit.set(Some(c2.clone())); }>"Edit"</button>
                            </div>
                            {var_text(&s(&c, "body"), "text-xs leading-[1.5]")}
                            <p class="text-xs text-muted">{format!("In {used} template{}", if used == 1 { "" } else { "s" })}</p>
                        </div>
                    }
                }).collect_view()}
            </div>
            <aside class="card w-full lg:w-[380px] shrink-0 p-6 flex flex-col gap-3">
                <form class="flex flex-col gap-3" on:submit=submit>
                    <h2 class="text-base leading-[1.4] font-semibold">{move || if edit.get().is_some() { "Edit clause" } else { "New clause" }}</h2>
                    <div><label class="label" for="cl-title">"Title"</label>
                        <input id="cl-title" class="input" required maxlength="120" prop:value=move || title.get() on:input=move |e| title.set(event_target_value(&e)) /></div>
                    <div><label class="label" for="cl-cat">"Category"</label>
                        <select id="cl-cat" class="input" prop:value=move || category.get() on:change=move |e| category.set(event_target_value(&e))>
                            {ct::CLAUSE_CATEGORIES.iter().map(|c| view! { <option value=*c>{*c}</option> }).collect_view()}
                        </select></div>
                    <div><span class="label">"Clause text"</span><RichText value=body label="Clause text" placeholder="" id="cl-body" min_height=140 headings=false /></div>
                    <div class="flex items-center gap-2">
                        <button class="btn-primary btn-sm" disabled=move || pending.get()>{move || if edit.get().is_some() { "Save clause" } else { "Add clause" }}</button>
                        {move || edit.get().is_some().then(|| view! {
                            <button type="button" class="btn-ghost btn-sm" on:click=move |_| clear()>"Cancel"</button>
                            <button type="button" class="btn-ghost btn-sm text-delayed ml-auto" on:click=archive>"Archive"</button>
                        })}
                    </div>
                    <p class="text-xs text-muted">"Editing a clause bumps its version. Contracts already sent keep the text they were signed with."</p>
                </form>
            </aside>
        </div>
    }
}
