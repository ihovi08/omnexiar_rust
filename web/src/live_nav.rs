//! Nav hover menus (src/components/shell/NavMenus.tsx, Figma 10 · Overlays & system → "Nav hover menus"). Hover a
//! nav tab for 150 ms (or focus it and press ↓) to open its menu; clicking the tab still goes to its main page.
//! Closes on pointer leave, Esc or navigation. Only pages the person can open are listed. Projects and Chat add
//! recent boards and chats from GET /api/nav-menu (loaded once, on first open). Staff only.
use crate::Me;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::use_location;
use serde::Deserialize;
use std::time::Duration;
use wasm_bindgen::JsCast;

#[derive(Clone, Deserialize, Default)]
struct Board { id: String, name: String, color: String }
#[derive(Clone, Deserialize, Default)]
struct Chan { id: String, name: String, unread: i64 }
#[derive(Clone, Deserialize, Default)]
struct Data { boards: Vec<Board>, channels: Vec<Chan>, dms: Vec<Chan>, expenses: bool }

#[derive(Clone)]
struct Item { label: String, href: String, meta: Option<String>, dot: Option<String>, action: bool }
struct Group { title: Option<&'static str>, items: Vec<Item> }

fn it(label: impl Into<String>, href: impl Into<String>) -> Item { Item { label: label.into(), href: href.into(), meta: None, dot: None, action: false } }
fn act(label: &str, href: &str) -> Item { Item { action: true, ..it(label, href) } }
fn plain(items: Vec<Item>) -> Group { Group { title: None, items } }

/// menuFor(): the groups for one tab, or None for a plain tab.
fn menu_for(href: &str, me: &Me, data: Option<&Data>) -> Option<Vec<Group>> {
    let role = me.role.as_str();
    let manager = role == "ADMIN" || role == "MANAGER";
    let pay = role == "ADMIN" || role == "FINANCE";
    match href {
        "/my-invoices" => Some(vec![plain(vec![it("Invoices", "/my-invoices"), it("Expenses", "/expenses")])]),
        "/projects" => {
            let mut g = vec![plain(vec![it("All boards", "/projects"), it("Portfolio", "/boards/portfolio")])];
            if let Some(d) = data.filter(|d| !d.boards.is_empty()) {
                g.push(Group { title: Some("Recent"), items: d.boards.iter().map(|b| Item { dot: Some(b.color.clone()), ..it(b.name.clone(), format!("/boards/{}", b.id)) }).collect() });
            }
            Some(g)
        }
        "/timesheet" => {
            let mut items = vec![it("Track", "/timesheet?tab=track"), it("Calendar", "/timesheet?tab=calendar"), it("Timesheet", "/timesheet?tab=sheet"), it("Reports", "/timesheet?tab=reports")];
            if manager { items.push(it("Team", "/timesheet?tab=team")); }
            items.push(it("Planning", "/timesheet?tab=planning"));
            items.push(it("Time off", "/timesheet?tab=timeoff"));
            if manager { items.push(it("Approvals", "/timesheet?tab=approvals")); }
            // Expense claims: staff paid through Omnexiar (subcontractors put their costs on their invoices).
            if data.is_some_and(|d| d.expenses) { items.push(it("Expenses", "/expenses")); }
            Some(vec![plain(items)])
        }
        "/contracts" if role == "ADMIN" => Some(vec![
            plain(vec![it("All contracts", "/contracts"), it("Templates", "/contracts/templates"), it("Clause library", "/contracts/templates?view=clauses"), it("Bulk send", "/contracts/bulk")]),
            plain(vec![act("+ New contract", "/contracts/new")]),
        ]),
        "/contracts" => Some(vec![plain(vec![it("All contracts", "/contracts")])]),
        "/finance" if pay => {
            let mut g = vec![plain(vec![it("Profit", "/finance?tab=profit"), it("Payroll", "/finance?tab=payroll"), it("Budgets", "/finance?tab=budgets"), it("Invoices", "/finance?tab=invoices"), it("Bills", "/finance?tab=bills"), it("Expenses", "/finance?tab=expenses")])];
            // An owner or Finance person who is also a contractor: their own invoices and claims at the end.
            if data.is_some_and(|d| !d.expenses) { g.push(Group { title: Some("Yours, as a contractor"), items: vec![it("Invoices", "/my-invoices"), it("Expenses", "/expenses")] }); }
            Some(g)
        }
        "/chat" => {
            let mut g = vec![];
            let meta = |c: &Chan| (c.unread > 0).then(|| c.unread.to_string());
            if let Some(d) = data {
                if !d.channels.is_empty() { g.push(Group { title: Some("Channels"), items: d.channels.iter().map(|c| Item { meta: meta(c), ..it(format!("# {}", c.name), format!("/chat/{}", c.id)) }).collect() }); }
                if !d.dms.is_empty() { g.push(Group { title: Some("Direct messages"), items: d.dms.iter().map(|c| Item { meta: meta(c), ..it(c.name.clone(), format!("/chat/{}", c.id)) }).collect() }); }
            }
            g.push(plain(vec![act("Open chat", "/chat")]));
            Some(g)
        }
        "/notes" => Some(vec![plain(vec![it("Home", "/notes"), it("Updates", "/notes/updates"), it("Templates", "/notes/templates"), it("Trash", "/notes/trash")])]),
        "/team" if role != "MEMBER" => {
            let mut items = vec![it("Members", "/team")];
            if manager || pay { items.push(it("Clients", "/team/clients")); }
            if pay { items.push(it("Contractors", "/team/subcontractors")); }
            Some(vec![plain(items)])
        }
        _ => None,
    }
}

thread_local! {
    /// Loaded once per page load, shared by the tabs.
    static DATA: std::cell::RefCell<Option<Data>> = const { std::cell::RefCell::new(None) };
}

/// Wraps one nav tab (the `h-full flex` cell around its link).
#[component]
pub fn NavMenu(href: &'static str, label: &'static str, children: Children) -> impl IntoView {
    let me = use_context::<RwSignal<Option<Me>>>();
    let open = RwSignal::new(false);
    let pos = RwSignal::new((0.0f64, 0.0f64));
    let data = RwSignal::new(DATA.with_borrow(|d| d.clone()));
    let anchor = NodeRef::<leptos::html::Div>::new();
    let panel = NodeRef::<leptos::html::Div>::new();
    let open_t = StoredValue::new(None::<TimeoutHandle>);
    let close_t = StoredValue::new(None::<TimeoutHandle>);
    // After a click the menu stays shut until the pointer leaves the tab.
    let suppressed = StoredValue::new(false);
    let groups = Memo::new(move |_| {
        let m = me.and_then(|m| m.get())?;
        if m.role == "CLIENT" { return None; }
        menu_for(href, &m, data.get().as_ref()).map(|g| g.len())
    });

    let show = move || {
        let Some(el) = anchor.get_untracked() else { return };
        let r = el.get_bounding_client_rect();
        let w = window().inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(1440.0);
        pos.set((r.left().min(w - 260.0), r.bottom() + 4.0));
        open.set(true);
        if (href == "/projects" || href == "/chat") && data.get_untracked().is_none() {
            spawn_local(async move {
                let Ok(r) = gloo_net::http::Request::get("/api/nav-menu").send().await else { return };
                if r.status() != 200 { return; }
                if let Ok(d) = r.json::<Data>().await {
                    DATA.with_borrow_mut(|x| *x = Some(d.clone()));
                    data.try_set(Some(d));
                }
            });
        }
    };
    let clear = move || {
        if let Some(h) = open_t.try_get_value().flatten() { h.clear(); }
        if let Some(h) = close_t.try_get_value().flatten() { h.clear(); }
    };
    let enter = move |_| {
        clear();
        if suppressed.get_value() || groups.get_untracked().is_none() { return; }
        open_t.set_value(set_timeout_with_handle(show, Duration::from_millis(150)).ok());
    };
    let leave = move |_| {
        clear();
        suppressed.set_value(false);
        close_t.set_value(set_timeout_with_handle(move || { open.try_set(false); }, Duration::from_millis(120)).ok());
    };
    // Close on the next frame, not during the click, so the link still navigates in the app.
    let dismiss = move |_| { clear(); suppressed.set_value(true); request_animation_frame(move || { open.try_set(false); }); };
    let location = use_location();
    Effect::new(move |_| { location.pathname.track(); location.search.track(); open.set(false); });
    let key = window_event_listener(leptos::ev::keydown, move |e| {
        if open.get_untracked() && e.key() == "Escape" {
            open.set(false);
            if let Some(a) = anchor.get_untracked().and_then(|el| el.query_selector("a").ok().flatten()).and_then(|a| a.dyn_into::<web_sys::HtmlElement>().ok()) { let _ = a.focus(); }
        }
    });
    let resize = window_event_listener(leptos::ev::resize, move |_| { open.try_set(false); });
    on_cleanup(move || { key.remove(); resize.remove(); clear(); });

    let links = move || panel.get_untracked().map(|p| {
        let list = p.query_selector_all("a").ok();
        (0..list.as_ref().map(|l| l.length()).unwrap_or(0)).filter_map(|i| list.as_ref()?.get(i)?.dyn_into::<web_sys::HtmlElement>().ok()).collect::<Vec<_>>()
    }).unwrap_or_default();
    let on_tab_key = move |e: leptos::ev::KeyboardEvent| {
        if e.key() == "ArrowDown" && groups.get_untracked().is_some() {
            e.prevent_default();
            show();
            request_animation_frame(move || { if let Some(a) = links().first() { let _ = a.focus(); } });
        }
    };
    let on_menu_key = move |e: leptos::ev::KeyboardEvent| {
        let l = links();
        if l.is_empty() { return; }
        let active = document().active_element();
        let i = l.iter().position(|a| active.as_ref().is_some_and(|x| x == a.unchecked_ref::<web_sys::Element>()));
        match e.key().as_str() {
            "ArrowDown" => { e.prevent_default(); let _ = l[i.map(|i| (i + 1) % l.len()).unwrap_or(0)].focus(); }
            "ArrowUp" => { e.prevent_default(); let _ = l[i.map(|i| (i + l.len() - 1) % l.len()).unwrap_or(l.len() - 1)].focus(); }
            "Tab" => open.set(false),
            _ => {}
        }
    };

    view! {
        <div node_ref=anchor class="h-full flex" on:mouseenter=enter on:mouseleave=leave on:click=dismiss on:keydown=on_tab_key>
            {children()}
            {move || (open.get() && groups.get().is_some()).then(|| {
                let m = me.and_then(|m| m.get_untracked());
                let gs = m.and_then(|m| menu_for(href, &m, data.get().as_ref())).unwrap_or_default();
                let (left, top) = pos.get();
                view! {
                    <div node_ref=panel role="menu" aria-label=format!("{label} pages") on:mouseenter=move |_| clear() on:mouseleave=leave on:keydown=on_menu_key
                        style=format!("left:{left}px;top:{top}px")
                        class="fixed z-[120] w-[244px] rounded-xl border border-hover bg-surface-2 p-1.5 shadow-elev-2 flex flex-col gap-0.5">
                        {gs.into_iter().enumerate().map(|(gi, g)| view! {
                            <div class={if gi > 0 { "flex flex-col gap-0.5 border-t border-line pt-1.5 mt-1" } else { "flex flex-col gap-0.5" }}>
                                {g.title.map(|t| view! { <p class="px-3 pt-1.5 pb-0.5 text-xs leading-[1.3] font-semibold text-faint">{t}</p> })}
                                {g.items.into_iter().map(|i| view! {
                                    <A href=i.href.clone() attr:role="menuitem" on:click=dismiss
                                        attr:class=if i.action {
                                            "h-[35px] px-3 rounded-lg flex items-center gap-2 text-sm leading-[1.5] outline-none hover:bg-hover focus-visible:bg-hover focus-visible:ring-2 focus-visible:ring-focus text-brand-soft"
                                        } else {
                                            "h-[35px] px-3 rounded-lg flex items-center gap-2 text-sm leading-[1.5] outline-none hover:bg-hover focus-visible:bg-hover focus-visible:ring-2 focus-visible:ring-focus text-fg"
                                        }>
                                        {i.dot.clone().map(|d| view! { <span class="size-2 rounded-full shrink-0" style=format!("background:{d}") aria-hidden="true"></span> })}
                                        <span class="flex-1 min-w-0 truncate">{i.label.clone()}</span>
                                        {i.meta.clone().map(|m| view! { <span class="text-xs text-warning shrink-0">{m}</span> })}
                                    </A>
                                }).collect_view()}
                            </div>
                        }).collect_view()}
                    </div>
                }
            })}
        </div>
    }
}
