//! Times → Reports (src/components/timesheet/ReportsTab.tsx, insights/ReportControls.tsx, timesheet/ShareReport.tsx).
//! Summary (Figma 2239:11909), detailed log (2240:11906) and saved reports (2235:12315). The server works out the
//! numbers and their wording (GET /api/times/reports); filters live in the URL so a report can be linked and saved.
use super::{BoardChip, Chip, SubtitleOverride};
use crate::api;
use crate::projects::Modal;
use crate::ui::{lucide, lucide as icon, toasts, Confirm, Svg};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::hooks::{use_navigate, use_query_map};
use leptos_router::NavigateOptions;
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct RpCfg {
    range: String,
    user_id: Option<String>,
    client_id: Option<String>,
    board_id: Option<String>,
    approval: String,
    invoice: String,
    billable: String,
}
#[derive(Clone, Deserialize, Default)]
struct RpOpt { id: String, name: String }
#[derive(Clone, Deserialize, Default)]
struct RpGroup { id: String, name: String, boards: Vec<RpOpt> }
#[derive(Clone, Deserialize, Default)]
struct RpRange { value: String, label: String }
#[derive(Clone, Deserialize, Default)]
#[serde(default)]
struct RpFilters { ranges: Vec<RpRange>, people: Vec<RpOpt>, clients: Vec<RpOpt>, boards: Vec<RpGroup> }
#[derive(Clone, Deserialize, Default)]
#[serde(default)]
struct RpKpi { title: String, value: String, caption: String, lock: bool, tone: Option<String> }
#[derive(Clone, Deserialize, Default)]
struct RpCell { text: String, cls: String }
#[derive(Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RpHeatPerson { name: String, total: String, status: String, status_cls: String, cells: Vec<RpCell> }
#[derive(Clone, Deserialize, Default)]
struct RpLink { wk: String, label: String, active: bool }
#[derive(Clone, Deserialize, Default)]
struct RpHeat { days: Vec<String>, links: Vec<RpLink>, people: Vec<RpHeatPerson> }
#[derive(Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RpProject {
    id: String,
    name: String,
    color: String,
    client: Option<String>,
    pct: f64,
    over: bool,
    logged: String,
    budget: String,
    budget_title: Option<String>,
    value: Option<String>,
    cost: Option<String>,
    margin: Option<String>,
}
#[derive(Clone, Deserialize, Default)]
struct RpProjects { title: String, sub: String, rows: Vec<RpProject> }
#[derive(Clone, Deserialize, Default)]
struct RpInvoice { id: String, number: String }
#[derive(Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RpEntry {
    title: String,
    board: Option<String>,
    color: Option<String>,
    note: Option<String>,
    person: String,
    when: String,
    dur: String,
    approval: String,
    tone: String,
    invoice: Option<RpInvoice>,
    value: Option<String>,
}
#[derive(Clone, Deserialize, Default)]
struct RpWeek { label: String, total: String, rows: Vec<RpEntry> }
#[derive(Clone, Deserialize, Default)]
struct RpLog { groups: Vec<RpWeek>, count: usize, page: usize, pages: usize, sort: String, range: String, total: String }
#[derive(Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RpSaved {
    id: String,
    name: String,
    bits: String,
    share: String,
    created_at: String,
    shared_with: Option<String>,
    shared_name: Option<String>,
    href: String,
}
#[derive(Clone, Deserialize, Default)]
struct RpOrg { id: String, name: String, people: Vec<String> }
#[derive(Clone, Deserialize, Default)]
#[serde(default)]
struct Reports {
    view: String,
    money: bool,
    subtitle: String,
    cfg: RpCfg,
    query: String,
    suggested: String,
    dirty: bool,
    filters: RpFilters,
    kpis: Vec<RpKpi>,
    heat: Option<RpHeat>,
    projects: Option<RpProjects>,
    log: Option<RpLog>,
    saved: Vec<RpSaved>,
    orgs: Vec<RpOrg>,
    me: String,
}

const QUERY_KEYS: [&str; 11] = ["view", "range", "person", "client", "board", "approval", "invoice", "billable", "page", "sort", "wk"];

/// reportToQuery: defaults are left out so URLs stay short.
fn rp_query(c: &RpCfg, view: &str) -> String {
    let mut q: Vec<String> = vec![];
    if view != "summary" { q.push(format!("view={view}")); }
    if c.range != "this-period" && !c.range.is_empty() { q.push(format!("range={}", c.range)); }
    if let Some(v) = &c.user_id { q.push(format!("person={v}")); }
    if let Some(v) = &c.client_id { q.push(format!("client={v}")); }
    if let Some(v) = &c.board_id { q.push(format!("board={v}")); }
    if c.approval != "all" && !c.approval.is_empty() { q.push(format!("approval={}", c.approval)); }
    if c.invoice != "all" && !c.invoice.is_empty() { q.push(format!("invoice={}", c.invoice)); }
    if c.billable != "all" && !c.billable.is_empty() { q.push(format!("billable={}", c.billable)); }
    q.join("&")
}
fn with_q(base: &str, q: &str) -> String { if q.is_empty() { base.to_string() } else { format!("{base}&{q}") } }
fn base_href(view: &str) -> String { if view == "summary" { "/timesheet?tab=reports".into() } else { format!("/timesheet?tab=reports&view={view}") } }
fn initials_dot(name: &str) -> impl IntoView {
    view! { <span aria-hidden="true" class="size-6 shrink-0 rounded-full bg-hover text-muted text-xs grid place-items-center">{crate::initials(name)}</span> }
}

#[derive(Clone, Copy)]
struct Ctx {
    reload: Callback<()>,
    go: Callback<String>,
}

#[component]
pub fn ReportsTab() -> impl IntoView {
    let q = use_query_map();
    let data = RwSignal::new(None::<Reports>);
    let error = RwSignal::new(None::<String>);
    let sub = use_context::<SubtitleOverride>();
    if let Some(s) = sub { s.0.set(None); }
    let load = move || {
        let qs = q.with_untracked(|m| QUERY_KEYS.iter().filter_map(|k| m.get(k).map(|v| format!("{k}={v}"))).collect::<Vec<_>>().join("&"));
        api::load::<Reports>(&format!("/api/times/reports?{qs}"), move |r| match r {
                Ok(r) => {
                    if let Some(s) = sub { s.0.try_set(Some(r.subtitle.clone())); }
                    error.try_set(None);
                    data.try_set(Some(r));
                }
                Err(e) if e.signed_out() => {}
                Err(e) => { error.try_set(Some(e.error)); }
            });
    };
    Effect::new(move |_| { q.with(|m| QUERY_KEYS.map(|k| m.get(k))); load(); });
    let nav = use_navigate();
    let ctx = Ctx {
        reload: Callback::new(move |_| load()),
        go: Callback::new(move |href: String| nav(&href, NavigateOptions { scroll: false, ..Default::default() })),
    };
    view! {
        {move || match (data.get(), error.get()) {
            (Some(r), _) => reports_body(r, ctx).into_any(),
            (None, Some(e)) => view! { <p class="text-sm text-delayed" role="alert">{e}</p> }.into_any(),
            (None, None) => view! { <div class="flex flex-col gap-4"><crate::ui::SkelCards n=4 /><div class="card"><crate::ui::SkelRows rows=4 /></div></div> }.into_any(),
        }}
    }
}

fn reports_body(r: Reports, ctx: Ctx) -> impl IntoView {
    let view = r.view.clone();
    let keep = rp_query(&r.cfg, "summary");
    let seg = {
        let items: Vec<(String, &'static str, bool)> = [("summary", "Summary"), ("detailed", "Detailed"), ("saved", "Saved")].into_iter()
            .map(|(v, l)| (if v == "saved" { base_href(v) } else { with_q(&base_href(v), &keep) }, l, v == view)).collect();
        view! {
            <nav aria-label="Report" class="seg">
                {items.into_iter().map(|(href, text, on)| view! {
                    <a href=href aria-current=on.then_some("page") class=if on { "seg-item seg-on" } else { "seg-item" }>{text}</a>
                }).collect_view()}
            </nav>
        }
    };
    if view == "saved" {
        return view! {
            <div class="space-y-4">
                <div class="flex flex-wrap items-center gap-3">{seg}</div>
                {saved_list(r, ctx)}
            </div>
        }.into_any();
    }
    let saving = RwSignal::new(false);
    let cfg_json = json!({
        "v": 2, "view": view, "range": r.cfg.range, "userId": r.cfg.user_id, "clientId": r.cfg.client_id, "boardId": r.cfg.board_id,
        "approval": r.cfg.approval, "invoice": r.cfg.invoice, "billable": r.cfg.billable,
    });
    let suggested = r.suggested.clone();
    let export_q = r.query.clone();
    view! {
        <div class="space-y-4">
            <div class="flex flex-wrap items-center gap-3">
                {seg}
                <div class="ml-auto flex items-center gap-2">
                    <button type="button" class="btn-secondary btn-sm" on:click=move |_| saving.set(true)>"Save view"</button>
                    {export_menu(export_q)}
                </div>
            </div>
            {filters(&r, ctx)}
            {if view == "summary" { summary(&r, ctx).into_any() } else { detailed(&r).into_any() }}
            {move || saving.get().then(|| view! { <SaveViewModal cfg=cfg_json.clone() suggested=suggested.clone() close=Callback::new(move |_| saving.set(false)) /> })}
        </div>
    }.into_any()
}

// ───────────── Controls (ReportControls.tsx) ─────────────

fn pill(label: &'static str, active: bool, on_change: impl Fn(String) + 'static, options: Vec<AnyView>) -> impl IntoView {
    let cls = if active {
        "relative inline-flex items-center h-control rounded-full text-xs font-medium bg-brand-subtle text-brand-text outline outline-1 outline-[#35557A]"
    } else {
        "relative inline-flex items-center h-control rounded-full text-xs font-medium bg-surface-2 text-fg hover:bg-hover"
    };
    view! {
        <label class=cls>
            <span class="sr-only">{label}</span>
            <select aria-label=label on:change=move |e| on_change(event_target_value(&e))
                class="appearance-none [field-sizing:content] bg-transparent h-full pl-4 pr-9 rounded-full cursor-pointer outline-none focus-visible:outline-2 focus-visible:outline-focus">
                {options}
            </select>
            <Svg html=icon(lucide::CHEVRON_DOWN, "size-3.5 absolute right-3.5 pointer-events-none") />
        </label>
    }
}
fn opt(value: &str, label: String, selected: bool) -> AnyView {
    view! { <option value=value.to_string() selected=selected>{label}</option> }.into_any()
}

fn filters(r: &Reports, ctx: Ctx) -> impl IntoView {
    let view = r.view.clone();
    let c = r.cfg.clone();
    let f = r.filters.clone();
    let go = move |edit: Box<dyn Fn(&mut RpCfg)>| {
        let mut n = c.clone();
        edit(&mut n);
        ctx.go.run(with_q("/timesheet?tab=reports", &rp_query(&n, &view)));
    };
    let go = std::rc::Rc::new(go);
    let some = |v: String| (!v.is_empty()).then_some(v);
    let g1 = go.clone();
    let g2 = go.clone();
    let g3 = go.clone();
    let g4 = go.clone();
    let g5 = go.clone();
    let g6 = go.clone();
    let g7 = go.clone();
    let range = pill("Date range", true, move |v| g1(Box::new(move |n| n.range = v.clone())),
        f.ranges.iter().map(|x| opt(&x.value, x.label.clone(), x.value == r.cfg.range)).collect());
    let person = (f.people.len() > 1).then(|| {
        let mut o = vec![opt("", "Everyone".into(), r.cfg.user_id.is_none())];
        o.extend(f.people.iter().map(|p| opt(&p.id, p.name.clone(), r.cfg.user_id.as_deref() == Some(p.id.as_str()))));
        pill("Person", r.cfg.user_id.is_some(), move |v| g2(Box::new(move |n| n.user_id = some(v.clone()))), o)
    });
    let client = (!f.clients.is_empty()).then(|| {
        let mut o = vec![opt("", "All clients".into(), r.cfg.client_id.is_none())];
        o.extend(f.clients.iter().map(|p| opt(&p.id, p.name.clone(), r.cfg.client_id.as_deref() == Some(p.id.as_str()))));
        pill("Client", r.cfg.client_id.is_some(), move |v| g3(Box::new(move |n| n.client_id = some(v.clone()))), o)
    });
    // Projects › Boards: a project's option covers all of its boards.
    let board = {
        let cur = r.cfg.board_id.clone().unwrap_or_default();
        let mut o = vec![opt("", "All boards".into(), cur.is_empty())];
        for g in &f.boards {
            if g.boards.is_empty() {
                o.push(opt(&g.id, g.name.clone(), cur == g.id));
            } else {
                let kids: Vec<AnyView> = std::iter::once(opt(&g.id, format!("{} · all boards", g.name), cur == g.id))
                    .chain(g.boards.iter().map(|b| opt(&b.id, b.name.clone(), cur == b.id))).collect();
                o.push(view! { <optgroup label=g.name.clone()>{kids}</optgroup> }.into_any());
            }
        }
        pill("Board", r.cfg.board_id.is_some(), move |v| g4(Box::new(move |n| n.board_id = some(v.clone()))), o)
    };
    const APPROVALS: [(&str, &str); 5] = [("all", "Any approval"), ("approved-submitted", "Approved + submitted"), ("approved", "Approved"), ("submitted", "Submitted"), ("draft", "Not submitted")];
    const BILLABLE: [(&str, &str); 3] = [("all", "Billable + non-billable"), ("billable", "Billable only"), ("non", "Non-billable only")];
    const INVOICE: [(&str, &str); 3] = [("all", "Any invoice"), ("not", "Not invoiced"), ("invoiced", "Invoiced")];
    let approval = pill("Approval", r.cfg.approval != "all", move |v| g5(Box::new(move |n| n.approval = v.clone())),
        APPROVALS.iter().map(|(k, l)| opt(k, if *k == "all" { l.to_string() } else { format!("Approval · {}", l.to_lowercase()) }, *k == r.cfg.approval)).collect());
    let billable = pill("Billable", r.cfg.billable != "all", move |v| g6(Box::new(move |n| n.billable = v.clone())),
        BILLABLE.iter().map(|(k, l)| opt(k, l.to_string(), *k == r.cfg.billable)).collect());
    let invoice = (r.money && r.view == "detailed").then(|| pill("Invoice", r.cfg.invoice != "all", move |v| g7(Box::new(move |n| n.invoice = v.clone())),
        INVOICE.iter().map(|(k, l)| opt(k, if *k == "all" { l.to_string() } else { format!("Invoice · {}", l.to_lowercase()) }, *k == r.cfg.invoice)).collect()));
    let reset_href = base_href(if r.view == "detailed" { "detailed" } else { "summary" });
    let dirty = r.dirty;
    view! {
        <div class="flex flex-wrap items-center gap-2" role="group" aria-label="Report filters">
            {range}{person}{client}{board}{approval}{billable}{invoice}
            {dirty.then(|| view! {
                <button type="button" class="ml-auto h-control px-4 rounded-full text-xs font-medium text-brand-text hover:bg-surface-2"
                    on:click=move |_| ctx.go.run(reset_href.clone())>"Reset"</button>
            })}
        </div>
    }
}

fn export_menu(q: String) -> impl IntoView {
    let items = [("entries", "Entries (CSV)"), ("people", "Hours by person (CSV)"), ("boards", "Hours by board (CSV)")];
    view! {
        <details class="relative group">
            <summary class="btn-secondary btn-sm list-none cursor-pointer [&::-webkit-details-marker]:hidden">
                <Svg html=icon(lucide::DOWNLOAD, "size-4") />"Export"<Svg html=icon(lucide::CHEVRON_DOWN, "size-3.5") />
            </summary>
            <div class="absolute right-0 mt-2 z-30 w-[220px] rounded-xl bg-surface-2 shadow-elev-2 p-1.5 flex flex-col">
                {items.into_iter().map(|(k, l)| view! {
                    <a href=format!("/api/reports/export?{}{}format={k}", q, if q.is_empty() { "" } else { "&" }) download="" rel="external"
                        class="min-h-11 px-3 rounded-lg flex items-center text-xs hover:bg-hover">{l}</a>
                }).collect_view()}
            </div>
        </details>
    }
}

#[component]
fn SaveViewModal(cfg: Value, suggested: String, close: Callback<()>) -> impl IntoView {
    let name = RwSignal::new(suggested);
    let err = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let input = NodeRef::<leptos::html::Input>::new();
    Effect::new(move |_| if let Some(el) = input.get() { let _ = el.focus(); el.select(); });
    let t = toasts();
    let submit = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        busy.set(true);
        let body = json!({ "name": name.get_untracked(), "config": cfg.clone() });
        spawn_local(async move {
            match api::post::<Value, _>("/api/times/reports/saved", &body).await {
                Ok(_) => { t.success("Report saved"); close.run(()); }
                Err(e) => { err.try_set(Some(e.error)); busy.try_set(false); }
            }
        });
    };
    view! {
        <Modal title="Save view" description="Saved reports keep these filters and open under Reports → Saved. Only you can see them." close=close>
            <form class="space-y-4" on:submit=submit>
                <div>
                    <label class="label" for="rep-name">"Name"</label>
                    <input node_ref=input id="rep-name" class="input" maxlength="60" required prop:value=move || name.get() on:input=move |e| name.set(event_target_value(&e)) />
                </div>
                {move || err.get().map(|e| view! { <p class="text-sm text-delayed" role="alert">{e}</p> })}
                <button class="btn-primary w-full" disabled=move || busy.get()>{move || if busy.get() { "Saving…" } else { "Save view" }}</button>
            </form>
        </Modal>
    }
}

// ───────────── Summary ─────────────

fn summary(r: &Reports, ctx: Ctx) -> impl IntoView {
    let money = r.money;
    let heat = r.heat.clone().unwrap_or_default();
    let projects = r.projects.clone().unwrap_or_default();
    let heat_base = with_q("/timesheet?tab=reports", &r.query);
    let _ = ctx;
    view! {
        <div class="grid sm:grid-cols-2 xl:grid-cols-4 gap-4">
            {r.kpis.iter().cloned().map(|k| view! {
                <article class="card p-6 flex flex-col gap-2">
                    <h3 class="text-xs text-muted flex items-center gap-1.5">
                        {k.title.clone()}
                        {k.lock.then(|| view! { <span role="img" aria-label="Owner and Finance only" class="inline-flex"><Svg html=icon(lucide::LOCK, "size-3 text-faint") /></span> })}
                    </h3>
                    <p class="text-2xl leading-[1.2] font-bold tabular-nums">{k.value.clone()}</p>
                    <p class=format!("text-xs {}", k.tone.clone().unwrap_or_else(|| "text-muted".into()))>{k.caption.clone()}</p>
                </article>
            }).collect_view()}
        </div>

        <section aria-labelledby="heat-title" class="card p-6 flex flex-col gap-4">
            <div class="flex flex-wrap items-center gap-4">
                <h2 id="heat-title" class="text-base leading-[1.4] font-semibold mr-auto">"Who worked when"</h2>
                <ul class="flex flex-wrap items-center gap-4 text-xs text-muted" aria-label="Legend">
                    <li class="flex items-center gap-1.5"><span class="size-3 rounded-[3px] bg-brand/55"></span>"Fewer hours"</li>
                    <li class="flex items-center gap-1.5"><span class="size-3 rounded-[3px] bg-brand"></span>"Up to 9 h"</li>
                    <li class="flex items-center gap-1.5"><span class="size-3 rounded-[3px] bg-warning"></span>"Over 9 h in a day"</li>
                    <li class="flex items-center gap-1.5"><span class="size-3 rounded-[3px] bg-violet-500/30"></span>"Leave"</li>
                </ul>
                {(!heat.links.is_empty()).then(|| view! {
                    <nav aria-label="Weeks" class="seg">
                        {heat.links.iter().map(|l| view! {
                            <a href=format!("{heat_base}&wk={}", l.wk) aria-current=l.active.then_some("page") class=if l.active { "seg-item seg-on" } else { "seg-item" }>{l.label.clone()}</a>
                        }).collect_view()}
                    </nav>
                })}
            </div>
            {if heat.people.is_empty() {
                view! { <p class="text-sm text-muted">"No one in this report."</p> }.into_any()
            } else {
                view! {
                    <div class="overflow-x-auto">
                        <table class="w-full text-xs border-separate border-spacing-[4px] min-w-[640px]">
                            <thead>
                                <tr>
                                    <th class="text-left font-normal text-muted w-[180px]"><span class="sr-only">"Person"</span></th>
                                    {heat.days.iter().map(|d| view! { <th class="font-normal text-muted py-1">{d.clone()}</th> }).collect_view()}
                                    <th class="text-right font-normal text-muted w-[124px]">"Total"</th>
                                </tr>
                            </thead>
                            <tbody>
                                {heat.people.iter().map(|p| view! {
                                    <tr>
                                        <th scope="row" class="text-left font-normal"><span class="flex items-center gap-2">{initials_dot(&p.name)}<span class="truncate">{p.name.clone()}</span></span></th>
                                        {p.cells.iter().map(|c| view! { <td class=format!("h-8 rounded-md text-center tabular-nums {}", c.cls)>{c.text.clone()}</td> }).collect_view()}
                                        // Spans, not <p>: globals.css left-aligns every paragraph, which would pull the totals off the right edge.
                                        <td class="text-right"><span class="block tabular-nums">{p.total.clone()}</span><span class=format!("block whitespace-nowrap {}", p.status_cls)>{p.status.clone()}</span></td>
                                    </tr>
                                }).collect_view()}
                            </tbody>
                        </table>
                    </div>
                }.into_any()
            }}
        </section>

        <section aria-labelledby="proj-title" class="card overflow-hidden">
            <div class="flex flex-wrap items-baseline gap-3 px-6 py-5">
                <h2 id="proj-title" class="text-base leading-[1.4] font-semibold mr-auto">{projects.title.clone()}</h2>
                <p class="text-xs text-muted">{projects.sub.clone()}</p>
            </div>
            {if projects.rows.is_empty() {
                view! { <p class="px-6 pb-6 text-sm text-muted">"No time logged against projects in this range."</p> }.into_any()
            } else {
                view! {
                    <div class="overflow-x-auto">
                        <table class="w-full text-xs min-w-[760px]">
                            <thead class="bg-surface-2">
                                <tr class="text-left text-muted">
                                    <th class="font-normal py-3 px-6">"Project"</th>
                                    <th class="font-normal py-3 px-3">"Client"</th>
                                    <th class="font-normal py-3 px-3">"Logged · budget used"</th>
                                    {money.then(|| view! {
                                        <th class="font-normal py-3 px-3 text-right">"Billable value"</th>
                                        <th class="font-normal py-3 px-3 text-right">"Cost"</th>
                                        <th class="font-normal py-3 px-6 text-right">"Margin"</th>
                                    })}
                                </tr>
                            </thead>
                            <tbody class="divide-y divide-line">
                                {projects.rows.iter().cloned().map(|b| {
                                    let tone = if b.over { "text-warning" } else { "text-muted" };
                                    view! {
                                        <tr>
                                            <td class="py-3 px-6"><a href=format!("/boards/{}", b.id) class="hover:underline"><BoardChip name=b.name.clone() color=b.color.clone() /></a></td>
                                            <td class="py-3 px-3 text-muted">{match b.client.clone() { Some(c) => view! { <span>{c}</span> }.into_any(), None => view! { <span class="text-faint">"—"</span> }.into_any() }}</td>
                                            <td class="py-3 px-3">
                                                <span class="flex items-center gap-3">
                                                    <span aria-hidden="true" class="w-[180px] h-1.5 rounded-full bg-track overflow-hidden">
                                                        <span class=if b.over { "block h-full rounded-full bg-warning" } else { "block h-full rounded-full bg-brand" } style=format!("width:{}%", b.pct)></span>
                                                    </span>
                                                    <span class=format!("tabular-nums whitespace-nowrap {tone}") title=b.budget_title.clone()>
                                                        <span class="text-fg">{b.logged.clone()}</span>{format!(" · {}", b.budget)}
                                                    </span>
                                                </span>
                                            </td>
                                            {money.then(|| {
                                                let value = b.value.clone().unwrap_or_default();
                                                view! {
                                                    <td class=if value == "—" { "py-3 px-3 text-right tabular-nums text-faint" } else { "py-3 px-3 text-right tabular-nums" }>{value.clone()}</td>
                                                    <td class="py-3 px-3 text-right tabular-nums">{b.cost.clone()}</td>
                                                    <td class="py-3 px-6 text-right font-semibold">{b.margin.clone()}</td>
                                                }
                                            })}
                                        </tr>
                                    }
                                }).collect_view()}
                            </tbody>
                        </table>
                    </div>
                }.into_any()
            }}
            {money.then(|| view! {
                <p class="px-6 py-3 bg-surface-2 flex items-center gap-2 text-xs text-muted">
                    <Svg html=icon(lucide::LOCK, "size-3.5") />"Cost and margin are visible to Owner and Finance only."
                </p>
            })}
        </section>
    }
}

// ───────────── Detailed log ─────────────

fn detailed(r: &Reports) -> impl IntoView {
    let money = r.money;
    let l = r.log.clone().unwrap_or_default();
    let base = r.query.clone();
    let link = move |page: usize, sort: &str| {
        let mut s = format!("/timesheet?tab=reports&{base}&sort={sort}");
        if page > 1 { s.push_str(&format!("&page={page}")); }
        s
    };
    let sort = l.sort.clone();
    let sort_th = {
        let link = link.clone();
        let sort = sort.clone();
        move |key: &'static str, label: &'static str, cls: &'static str| {
            let on = sort == key;
            view! {
                <th class=format!("font-normal py-3 px-3 {cls}") aria-sort=if on { "descending" } else { "none" }>
                    <a href=link(1, key) class=if on { "inline-flex items-center gap-1 min-h-11 hover:text-fg text-fg" } else { "inline-flex items-center gap-1 min-h-11 hover:text-fg" }>
                        {label}<Svg html=icon(lucide::ARROW_DOWN_UP, "size-3") />
                    </a>
                </th>
            }
        }
    };
    let cols = if money { 7 } else { 5 };
    let (page, pages) = (l.page, l.pages);
    let prev = (page > 1).then(|| link(page - 1, &sort));
    let next = (page < pages).then(|| link(page + 1, &sort));
    view! {
        <section aria-label="Detailed log" class="card overflow-hidden">
            {if l.count == 0 {
                view! { <p class="p-6 text-sm text-muted">"No entries match these filters."</p> }.into_any()
            } else {
                view! {
                    <div class="overflow-x-auto">
                        <table class="w-full text-xs min-w-[860px]">
                            <thead class="bg-surface-2">
                                <tr class="text-left text-muted">
                                    <th class="font-normal py-3 px-6">"Entry"</th>
                                    <th class="font-normal py-3 px-3">"Person"</th>
                                    {sort_th("when", "When", "")}
                                    {sort_th("duration", "Duration", "text-right")}
                                    <th class="font-normal py-3 px-3">"Approval"</th>
                                    {money.then(|| view! { <th class="font-normal py-3 px-3">"Invoice"</th> })}
                                    {money.then(|| sort_th("value", "Value", "text-right pr-6"))}
                                </tr>
                            </thead>
                            <tbody>
                                {l.groups.iter().cloned().map(|g| view! {
                                    <tr class="border-t border-line bg-surface">
                                        <th colspan=(cols - 1).to_string() scope="colgroup" class="text-left font-normal py-2.5 px-6 text-muted">{g.label.clone()}</th>
                                        <td class="py-2.5 px-6 text-right text-muted whitespace-nowrap">{g.total.clone()}</td>
                                    </tr>
                                    {g.rows.into_iter().map(|e| entry_row(e, money)).collect_view()}
                                }).collect_view()}
                            </tbody>
                        </table>
                    </div>
                }.into_any()
            }}
            <div class="flex flex-wrap items-center gap-4 px-6 py-3 bg-surface-2 text-xs">
                <span class="text-muted mr-auto">{l.range.clone()}</span>
                <nav aria-label="Pages" class="flex items-center gap-1">
                    {match prev {
                        Some(h) => view! { <a href=h aria-label="Previous page" class="size-control grid place-items-center rounded-full hover:bg-hover"><Svg html=icon(lucide::CHEVRON_LEFT, "size-4") /></a> }.into_any(),
                        None => view! { <span class="size-control"></span> }.into_any(),
                    }}
                    {match next {
                        Some(h) => view! { <a href=h aria-label="Next page" class="size-control grid place-items-center rounded-full hover:bg-hover"><Svg html=icon(lucide::CHEVRON_RIGHT, "size-4") /></a> }.into_any(),
                        None => view! { <span class="size-control"></span> }.into_any(),
                    }}
                </nav>
                <span class="text-sm font-semibold tabular-nums">{l.total.clone()}</span>
            </div>
        </section>
    }
}

fn entry_row(e: RpEntry, money: bool) -> impl IntoView {
    let tone: &'static str = match e.tone.as_str() { "green" => "green", "amber" => "amber", "red" => "red", _ => "muted" };
    view! {
        <tr class="border-t border-line">
            <td class="py-3 px-6">
                <p class="text-sm leading-[1.4]">{e.title.clone()}</p>
                <p class="mt-1 flex items-center gap-2">
                    {e.board.clone().map(|b| view! { <BoardChip name=b color=e.color.clone().unwrap_or_default() /> })}
                    {e.note.clone().map(|n| view! { <span class="text-muted truncate max-w-[240px]">{n}</span> })}
                </p>
            </td>
            <td class="py-3 px-3"><span class="flex items-center gap-2 whitespace-nowrap">{initials_dot(&e.person)}{e.person.clone()}</span></td>
            <td class="py-3 px-3 text-muted whitespace-nowrap">{e.when.clone()}</td>
            <td class="py-3 px-3 text-right font-semibold tabular-nums text-sm">{e.dur.clone()}</td>
            <td class="py-3 px-3"><Chip tone=tone>{e.approval.clone()}</Chip></td>
            {money.then(|| view! {
                <td class="py-3 px-3">
                    {match e.invoice.clone() {
                        Some(i) => view! { <a href=format!("/finance/invoices/{}", i.id) rel="external"><Chip tone="blue">{i.number}</Chip></a> }.into_any(),
                        None => view! { <span class="text-muted whitespace-nowrap">"Not invoiced"</span> }.into_any(),
                    }}
                </td>
                <td class="py-3 px-6 text-right tabular-nums">
                    {match e.value.clone() {
                        Some(v) => view! { <span>{v}</span> }.into_any(),
                        None => view! { <span class="text-faint">"—"</span> }.into_any(),
                    }}
                </td>
            })}
        </tr>
    }
}

// ───────────── Saved ─────────────

fn saved_list(r: Reports, ctx: Ctx) -> impl IntoView {
    if r.saved.is_empty() {
        return view! {
            <section class="card px-6 pt-5 pb-6 flex flex-col gap-3">
                <div class="flex flex-col items-center gap-2.5 pt-6 pb-2 text-center">
                    <span class="size-14 rounded-full bg-brand-subtle grid place-items-center"><Svg html=icon(lucide::FILE_TEXT, "size-6 text-brand-text") /></span>
                    <h3 class="text-base leading-[1.4] font-semibold text-fg">"No saved reports yet"</h3>
                    <p class="text-xs leading-[1.5] text-muted max-w-[420px]">"Set up a summary or detailed report with the filters you need, then Save view."</p>
                    <div class="flex flex-wrap justify-center gap-2">
                        <a href="/timesheet?tab=reports" class="inline-flex items-center justify-center h-control px-4 rounded-full bg-brand text-white text-xs leading-[1.3] font-medium hover:bg-brand-600">"Build a report"</a>
                    </div>
                </div>
            </section>
        }.into_any();
    }
    let deleting = RwSignal::new(None::<(String, String)>);
    let sharing = RwSignal::new(None::<RpSaved>);
    let orgs = StoredValue::new(r.orgs.clone());
    let me = r.me.clone();
    let t = toasts();
    view! {
        <ul class="grid md:grid-cols-2 gap-4">
            {r.saved.iter().cloned().map(|s| {
                let (id, name) = (s.id.clone(), s.name.clone());
                let s2 = s.clone();
                view! {
                    <li class="card p-6 flex flex-col gap-3">
                        <div class="flex items-start gap-2">
                            <h2 class="flex-1 text-xl leading-[1.3] font-semibold">{s.name.clone()}</h2>
                            {(!orgs.with_value(|o| o.is_empty())).then(|| view! {
                                <button type="button" on:click=move |_| sharing.set(Some(s2.clone()))
                                    class="h-control px-3 rounded-full border border-line text-xs font-medium inline-flex items-center gap-1.5 hover:bg-surface-2">
                                    <Svg html=icon(lucide::USERS, "size-3.5") />{if s.shared_with.is_some() { "Sharing" } else { "Share to portal" }}
                                </button>
                            })}
                            <button type="button" aria-label=format!("Delete saved report {name}") on:click=move |_| deleting.set(Some((id.clone(), name.clone())))
                                class="size-control grid place-items-center rounded-full text-muted hover:text-delayed hover:bg-hover">
                                <Svg html=icon(lucide::TRASH, "size-4") />
                            </button>
                        </div>
                        <p class="text-xs text-muted">{s.bits.clone()}</p>
                        {s.shared_name.clone().map(|n| view! { <span class="tag-done self-start">{format!("In {n} portal · hours only")}</span> })}
                        <div class="flex items-center gap-2 mt-2">
                            {initials_dot(&me)}
                            <span class="flex-1 text-xs text-muted">
                                {format!("Saved {} · {}", crate::ui::ago(&s.created_at), if s.shared_with.is_some() { "you and the client" } else { "only you" })}
                            </span>
                            <a href=s.href.clone() class="h-control px-4 rounded-full bg-ink text-brand-text text-xs font-medium grid place-items-center hover:bg-surface-2">"Open"</a>
                        </div>
                    </li>
                }
            }).collect_view()}
        </ul>
        {move || deleting.get().map(|(id, name)| view! {
            <Confirm title=format!("Delete “{name}”?") body="Only the saved filters are deleted — no time entries change." confirm_label="Delete" danger=true
                on_cancel=Callback::new(move |_| deleting.set(None))
                on_confirm=Callback::new(move |_| {
                    let id = id.clone();
                    deleting.set(None);
                    spawn_local(async move {
                        match api::post::<Value, _>(&format!("/api/times/reports/saved/{id}/delete"), &json!({})).await {
                            Ok(_) => { t.success("Report deleted"); ctx.reload.run(()); }
                            Err(e) => t.error(e.error),
                        }
                    });
                }) />
        })}
        {move || sharing.get().map(|s| view! { <ShareModal s=s orgs=orgs.get_value() close=Callback::new(move |_| sharing.set(None)) done=Callback::new(move |_| { sharing.set(None); ctx.reload.run(()); }) /> })}
    }.into_any()
}

#[component]
fn ShareModal(s: RpSaved, orgs: Vec<RpOrg>, close: Callback<()>, done: Callback<()>) -> impl IntoView {
    let org = RwSignal::new(s.shared_with.clone().or_else(|| orgs.first().map(|o| o.id.clone())).unwrap_or_default());
    let busy = RwSignal::new(false);
    let t = toasts();
    let orgs = StoredValue::new(orgs);
    let id = StoredValue::new(s.id.clone());
    let shared_with = s.shared_with.clone();
    let run = move |to: Option<String>| {
        busy.set(true);
        let label = to.as_ref().map(|o| orgs.with_value(|l| l.iter().find(|x| &x.id == o).map(|x| x.name.clone()).unwrap_or_default()));
        spawn_local(async move {
            match api::post::<Value, _>(&format!("/api/times/reports/saved/{}/share", id.get_value()), &json!({ "orgId": to })).await {
                Ok(_) => { t.success(match label { Some(n) => format!("Shared with {n}"), None => "No longer shared".into() }); done.run(()); }
                Err(e) => { t.error(e.error); busy.try_set(false); }
            }
        });
    };
    let picked = move || orgs.with_value(|l| l.iter().find(|x| x.id == org.get()).cloned());
    let title = Signal::derive(move || picked().map(|p| format!("Share with {}", p.name)).unwrap_or_else(|| "Share to portal".into()));
    let sw = shared_with.clone();
    view! {
        <Modal title=title description=format!("“{}” · {}", s.name, s.share) size="520" close=close>
            <div class="flex flex-col gap-4">
                <div>
                    <label class="label" for=format!("share-{}", s.id)>"Client"</label>
                    <select id=format!("share-{}", s.id) class="input" on:change=move |e| org.set(event_target_value(&e))>
                        {orgs.get_value().into_iter().map(|o| { let sel = o.id == org.get_untracked(); view! { <option value=o.id.clone() selected=sel>{o.name}</option> } }).collect_view()}
                    </select>
                </div>
                {move || picked().map(|p| view! {
                    <p class="rounded-lg bg-surface-2 px-3 py-2.5 text-xs leading-[1.5] text-muted">
                        {format!("Shows in {}’s portal under Shared{}. It updates as time is approved — no separate login or link.", p.name,
                            if p.people.is_empty() { String::new() } else { format!(" for {}", p.people.join(", ")) })}
                    </p>
                })}
                <ul class="text-xs leading-[1.5] text-muted list-disc pl-4">
                    <li>"Rates, values and costs are never shown: the client sees hours per task."</li>
                    <li>"Only time on boards shared with this client is included. Task notes are never shown."</li>
                </ul>
                <div class="flex items-center gap-3">
                    {shared_with.is_some().then(|| view! {
                        <button type="button" class="btn-ghost btn-sm text-delayed hover:text-delayed" disabled=move || busy.get() on:click=move |_| run(None)>"Stop sharing"</button>
                    })}
                    <span class="flex-1"></span>
                    <button type="button" class="btn-ghost btn-sm" on:click=move |_| close.run(())>"Cancel"</button>
                    <button type="button" class="btn-primary btn-sm" disabled=move || busy.get() || org.get().is_empty() || Some(org.get()) == sw
                        on:click=move |_| run(Some(org.get_untracked()))>{move || if busy.get() { "Sharing…" } else { "Share" }}</button>
                </div>
            </div>
        </Modal>
    }
}
