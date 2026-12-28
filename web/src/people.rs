//! People → Members (src/app/(app)/team/page.tsx, src/components/team/TeamTable.tsx and InvitePanel.tsx).
//! Figma People — Members 2031:2075 (table 2031:2196) and member drawer 2482:22323. Owners change role, approving
//! manager and job title in the member dialog, reset 2FA and deactivate / reactivate accounts, and invite teammates.
//! The Clients and Contractors tabs lead to their own pages (clients.rs, subk.rs). Chat isn't ported, so rows have no
//! Message button.
use crate::{api, ui::{self, lucide, Confirm, Svg}, Avatar};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};

fn s(v: &Value, k: &str) -> String { v[k].as_str().unwrap_or_default().to_string() }
fn os(v: &Value, k: &str) -> Option<String> { v[k].as_str().map(str::to_string) }
fn b(v: &Value, k: &str) -> bool { v[k].as_bool().unwrap_or(false) }

const NO_ACCESS: &str = "People is for owners, managers and Finance.";
const ROLES: [(&str, &str); 4] = [("ADMIN", "Owner"), ("MANAGER", "Manager"), ("FINANCE", "Finance"), ("MEMBER", "Member")];
const ROLE_OPTIONS: [(&str, &str); 4] = [("MEMBER", "Member"), ("MANAGER", "Manager"), ("FINANCE", "Finance"), ("ADMIN", "Owner")];
const TH: &str = "h-9 py-0 px-1 text-xs leading-[1.3] font-semibold text-faint whitespace-nowrap";
const LINK: &str = "inline-flex items-center min-h-11 -my-3 font-medium text-brand-text hover:underline";
const MAX_INVITES: usize = 50;

fn role_label(r: &str) -> String { ROLES.iter().find(|x| x.0 == r).map(|x| x.1.to_string()).unwrap_or_else(|| r.to_string()) }
fn role_help(r: &str) -> &'static str {
    match r {
        "ADMIN" => "Owners manage people, settings, rates and every client.",
        "MANAGER" => "Managers approve timesheets and time off for their people and can void contracts.",
        "FINANCE" => "Finance runs payroll and invoicing and sees pay and rates.",
        _ => "Members track time, chat and see contracts shared with them.",
    }
}
fn valid_email(e: &str) -> bool {
    let e = e.trim();
    let Some((l, d)) = e.split_once('@') else { return false };
    !l.is_empty() && !d.contains('@') && !e.chars().any(char::is_whitespace)
        && d.rfind('.').is_some_and(|i| i > 0 && i + 1 < d.len())
}
/// The emails in pasted text (one per line or separated by commas, semicolons or <…>).
fn emails_in(text: &str) -> Vec<String> {
    text.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '<' | '>' | '"')).filter(|t| valid_email(t)).map(str::to_string).collect()
}
fn first_name(n: &str) -> String { n.split(' ').next().unwrap_or(n).to_string() }

/// "Lucide shield-check filled in the delivered colour with the check cut out".
const SHIELD: &str = r#"<svg aria-hidden="true" viewBox="0 0 24 24" class="size-3.5 shrink-0" fill="none" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1z" class="fill-delivered stroke-delivered"/><path d="m9 12 2 2 4-4" class="stroke-surface"/></svg>"#;
/// Lucide "mail" filled with Action Blue, flap in the surface colour.
const MAIL: &str = r#"<svg aria-hidden="true" viewBox="0 0 24 24" class="size-4 shrink-0" fill="none" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="2" y="4" width="20" height="16" rx="2" class="fill-brand stroke-brand"/><path d="m22 7-8.991 5.727a2 2 0 0 1-2.009 0L2 7" class="stroke-surface"/></svg>"#;

/// POST and report a failure as a toast. True when it worked.
async fn call(t: ui::Toasts, path: String, body: Value) -> Option<Value> {
    match api::post::<Value, _>(&path, &body).await {
        Ok(v) => Some(v),
        Err(e) => { if !e.signed_out() { t.error(e.error); } None }
    }
}

/// The invite form keeps its state across page reloads (after sending, the list refreshes but the message stays).
#[derive(Clone, Copy)]
struct Invite {
    rows: RwSignal<Vec<(u32, RwSignal<String>, RwSignal<String>)>>,
    next: StoredValue<u32>,
    role: RwSignal<String>,
    per_person: RwSignal<bool>,
    ok: RwSignal<Option<String>>,
    error: RwSignal<Option<String>>,
    links: RwSignal<Vec<String>>,
    pending: RwSignal<bool>,
    /// Rows are created from event handlers; they belong to the page, not to the row that happened to create them
    /// (a pasted list replaces that row, which would take the new rows' signals with it).
    owner: StoredValue<Owner>,
}
impl Invite {
    fn new() -> Self {
        let me = Self {
            rows: RwSignal::new(vec![]), next: StoredValue::new(0), role: RwSignal::new("MEMBER".into()), per_person: RwSignal::new(false),
            ok: RwSignal::new(None), error: RwSignal::new(None), links: RwSignal::new(vec![]), pending: RwSignal::new(false),
            owner: StoredValue::new(Owner::current().expect("People runs inside the app")),
        };
        me.reset();
        me
    }
    fn row(&self, email: &str, role: &str) -> (u32, RwSignal<String>, RwSignal<String>) {
        let id = self.next.get_value();
        self.next.set_value(id + 1);
        self.owner.with_value(|o| o.with(|| (id, RwSignal::new(email.to_string()), RwSignal::new(role.to_string()))))
    }
    fn reset(&self) {
        let r = self.role.get_untracked();
        let rows = vec![self.row("", &r), self.row("", &r)];
        self.rows.set(rows);
    }
}

#[component]
pub fn People() -> impl IntoView {
    let data = RwSignal::new(None::<Value>);
    let error = RwSignal::new(None::<String>);
    let load = move || spawn_local(async move {
        match api::get::<Value>("/api/people").await {
            Ok(v) => { error.try_set(None); data.try_set(Some(v)); }
            Err(e) if e.signed_out() => {}
            // Members don't have People (no tab, no page).
            Err(e) if e.error == NO_ACCESS => { let _ = window().location().replace("/dashboard"); }
            Err(e) => { error.try_set(Some(e.error)); }
        }
    });
    load();
    let reload = Callback::new(move |_| load());
    let open = RwSignal::new(None::<String>);
    let invite = Invite::new();
    document().set_title("People");
    view! {
        {move || match (data.get(), error.get()) {
            (_, Some(e)) => view! { <div class="page"><p class="text-sm text-delayed" role="alert">{e}</p></div> }.into_any(),
            (None, None) => view! { <crate::ui::SkelPage kind="list" /> }.into_any(),
            (Some(d), None) => page(d, open, reload, invite),
        }}
        {move || {
            let d = data.get()?;
            let id = open.get()?;
            let u = d["people"].as_array()?.iter().find(|p| s(p, "id") == id)?.clone();
            let managers: Vec<(String, String)> = d["managers"].as_array().cloned().unwrap_or_default().iter()
                .filter(|m| s(m, "id") != id).map(|m| (s(m, "id"), s(m, "name"))).collect();
            Some(drawer(u, s(&d, "me"), b(&d, "canManage"), b(&d, "canPay"), managers, Callback::new(move |_| open.set(None)), reload))
        }}
    }
}

fn page(d: Value, open: RwSignal<Option<String>>, reload: Callback<()>, invite: Invite) -> AnyView {
    let admin = b(&d, "canManage");
    let can_pay = b(&d, "canPay");
    let clients = b(&d, "clientsTab");
    let sub = if admin {
        "Invite people, set roles and managers, and deactivate accounts when someone leaves. Click a person to see their details."
    } else {
        "Everyone in your workspace. Click a person to see their details."
    };
    let mut tabs = vec![("/team", "Members", true)];
    if clients { tabs.push(("/team/clients", "Clients", false)); }
    if can_pay { tabs.push(("/team/subcontractors", "Contractors", false)); }
    let invites = d["invites"].as_array().cloned().unwrap_or_default();
    let grid = if admin { "grid lg:grid-cols-[1fr_384px] gap-4 row-stretch" } else { "" };
    view! {
        <div class="page space-y-8">
            <div class="flex flex-wrap lg:flex-nowrap items-start gap-4 [&>*:not(:first-child)]:shrink-0">
                <div class="mr-auto min-w-0 lg:flex-1">
                    <h1 class="h1">"People"</h1>
                    <p class="text-sm leading-[1.5] text-muted mt-1"><span class="block max-w-[582px]">{sub}</span></p>
                </div>
                {(tabs.len() > 1).then(|| view! {
                    <nav aria-label="People view" class="seg">
                        {tabs.into_iter().map(|(href, label, on)| view! {
                            <a href=href aria-current=on.then_some("page") class=if on { "seg-item seg-on" } else { "seg-item" }>{label}</a>
                        }).collect_view()}
                    </nav>
                })}
            </div>
            <div class=grid>
                {table(&d, open, reload)}
                {admin.then(|| view! {
                    <div class="space-y-4">
                        {invite_panel(invite, reload)}
                        {(!invites.is_empty()).then(|| pending_invites(invites, invite, reload))}
                    </div>
                })}
            </div>
        </div>
    }.into_any()
}

// ───────────── Table ─────────────

fn table(d: &Value, open: RwSignal<Option<String>>, reload: Callback<()>) -> impl IntoView {
    let me_id = s(d, "me");
    let admin = b(d, "canManage");
    let people = d["people"].as_array().cloned().unwrap_or_default();
    let t = ui::toasts();
    let phone = people.clone();
    let me2 = me_id.clone();
    view! {
        // Phones: one card per person; tapping opens the same details dialog (role, manager, 2FA and pay live there).
        <ul class="md:hidden flex flex-col gap-2" aria-label="Members">
            {phone.into_iter().map(|u| {
                let id = s(&u, "id");
                let name = s(&u, "name");
                let active = b(&u, "active");
                let you = id == me2;
                let sub_line = format!("{}{}", os(&u, "title").map(|t| format!("{t} · ")).unwrap_or_default(), s(&u, "email"));
                let hours = u["weekSec"].as_f64().map(|w| format!("{:.1} h this week", w / 3600.0));
                let role = role_label(&s(&u, "role")).to_string();
                view! {
                    <li><button type="button" aria-haspopup="dialog" on:click=move |_| open.set(Some(id.clone()))
                        class=if active { "card w-full p-4 flex items-center gap-3 text-left active:bg-surface-2" } else { "card w-full p-4 flex items-center gap-3 text-left opacity-50" }>
                        <span class="relative shrink-0">
                            <Avatar name=name.clone() size=40 photo=os(&u, "photo") />
                            {b(&u, "online").then(|| view! { <span class="absolute right-0 bottom-0 size-2.5 rounded-full bg-delivered ring-2 ring-surface" aria-label="Online"></span> })}
                        </span>
                        <span class="min-w-0 flex-1">
                            <span class="block text-[15px] leading-[1.4] font-semibold truncate">{name}{you.then(|| view! { <span class="text-muted font-normal">" (you)"</span> })}</span>
                            <span class="block text-[13px] leading-[1.5] text-muted truncate">{sub_line}</span>
                            <span class="flex flex-wrap items-center gap-x-2 gap-y-1 mt-1 text-[13px] leading-[1.5] text-faint">
                                <span class="tag-new">{role.to_lowercase()}</span>
                                {b(&u, "subcontractor").then(|| view! { <span class="tag-violet">"Contractor"</span> })}
                                {(!active).then(|| view! { <span class="tag-new">"deactivated"</span> })}
                                {hours.map(|h| view! { <span class="tabular-nums">{h}</span> })}
                            </span>
                        </span>
                        <Svg html=lucide(lucide::CHEVRON_RIGHT, "size-4 text-faint shrink-0") />
                    </button></li>
                }
            }).collect_view()}
        </ul>
        <div class="card overflow-x-auto max-md:hidden">
            <table class="w-full text-sm min-w-[720px]">
                <thead class="bg-surface-2">
                    <tr class="text-left">
                        <th class=format!("{TH} pl-4")>"Person"</th>
                        <th class=format!("{TH} w-[148px]")>"Role"</th>
                        <th class=format!("{TH} w-[80px]")>"2FA"</th>
                        <th class=format!("{TH} w-[72px] text-right")>"Tasks"</th>
                        <th class=format!("{TH} w-[128px] text-right")>"Hours this week"</th>
                        <th class=format!("{TH} w-[56px] pr-4")><span class="sr-only">"Message"</span></th>
                    </tr>
                </thead>
                <tbody>
                    {people.into_iter().map(|u| {
                        let id = s(&u, "id");
                        let name = s(&u, "name");
                        let role = s(&u, "role");
                        let active = b(&u, "active");
                        let you = id == me_id;
                        let sub_line = format!("{}{}", os(&u, "title").map(|t| format!("{t} · ")).unwrap_or_default(), s(&u, "email"));
                        let (id1, id2, id3) = (id.clone(), id.clone(), id.clone());
                        let row_class = move || {
                            let mut c = String::from("border-t border-line h-16 cursor-pointer hover:bg-surface-2/60");
                            if !active { c.push_str(" opacity-50"); }
                            if open.get().as_deref() == Some(id1.as_str()) { c.push_str(" bg-brand-subtle"); }
                            c
                        };
                        let mfa = u["mfa"].as_bool();
                        let week = u["weekSec"].as_f64();
                        let role_cell = if admin {
                            let (n2, r0) = (name.clone(), role.clone());
                            let busy = RwSignal::new(false);
                            view! {
                                <span class="relative flex items-center w-[128px] h-11">
                                    <span aria-hidden="true" class="absolute inset-x-0 top-1/2 -translate-y-1/2 h-control rounded-full border border-hover bg-surface-2 pointer-events-none"></span>
                                    <select class="relative w-full h-11 appearance-none bg-transparent border-0 rounded-full pl-3.5 pr-7 text-sm leading-[1.5] text-fg cursor-pointer"
                                        aria-label=format!("Role for {name}") disabled=move || busy.get()
                                        on:change=move |ev| {
                                            let r = event_target_value(&ev);
                                            let (id, n) = (id3.clone(), n2.clone());
                                            busy.set(true);
                                            spawn_local(async move {
                                                if call(t, format!("/api/people/{id}/role"), json!({ "role": r })).await.is_some() {
                                                    t.success(format!("{n} is now {}", role_label(&r).to_lowercase()));
                                                }
                                                busy.try_set(false);
                                                reload.run(());
                                            });
                                        }>
                                        {ROLES.iter().map(|(v, l)| view! { <option value=*v selected=r0 == *v>{*l}</option> }).collect_view()}
                                    </select>
                                    <span class="absolute right-2.5 pointer-events-none text-muted"><Svg html=lucide(lucide::CHEVRON_DOWN, "size-3.5") /></span>
                                </span>
                            }.into_any()
                        } else {
                            view! { <span class="tag-new">{role_label(&role).to_lowercase()}</span> }.into_any()
                        };
                        view! {
                            <tr class=row_class on:click=move |_| open.set(Some(id2.clone()))>
                                <td class="pl-4 pr-1 py-2.5">
                                    <div class="flex items-center gap-3">
                                        <span class="relative shrink-0">
                                            <Avatar name=name.clone() size=40 photo=os(&u, "photo") />
                                            {b(&u, "online").then(|| view! { <span class="absolute right-0 bottom-0 size-2.5 rounded-full bg-delivered ring-2 ring-surface" aria-label="Online"></span> })}
                                        </span>
                                        <div class="min-w-0 flex flex-col gap-0.5">
                                            <p class="font-semibold leading-[1.5]">
                                                <button type="button" class="text-left hover:underline focus-visible:underline" aria-haspopup="dialog">{name.clone()}</button>
                                                {you.then(|| view! { <span class="text-muted font-normal">" (you)"</span> })}
                                                {b(&u, "subcontractor").then(|| view! { <span class="tag-violet ml-2">"Contractor"</span> })}
                                                {(!active).then(|| view! { <span class="tag-new ml-2">"deactivated"</span> })}
                                            </p>
                                            <p class="text-xs leading-[1.5] text-muted truncate">{sub_line}</p>
                                        </div>
                                    </div>
                                </td>
                                <td class="px-1" on:click=move |ev| if admin { ev.stop_propagation() }>{role_cell}</td>
                                <td class="px-1">{match mfa {
                                    None => view! { <span class="text-faint">"—"</span> }.into_any(),
                                    Some(true) => view! { <span class="text-xs leading-[1.3] font-medium text-delivered inline-flex items-center gap-1"><span class="contents" inner_html=SHIELD></span>"on"</span> }.into_any(),
                                    Some(false) => view! { <span class="tag-warning">"off"</span> }.into_any(),
                                }}</td>
                                <td class="px-1 text-right tabular-nums">{u["tasks"].as_i64().unwrap_or(0)}</td>
                                <td class="px-1 text-right tabular-nums">{match week {
                                    None => view! { <span class="text-faint">"—"</span> }.into_any(),
                                    Some(w) => format!("{:.1}", w / 3600.0).into_any(),
                                }}</td>
                                <td class="pl-2 pr-4"></td>
                            </tr>
                        }
                    }).collect_view()}
                </tbody>
            </table>
        </div>
    }
}

// ───────────── Member dialog (a centred modal sized to its content) ─────────────

#[derive(Clone, Copy, PartialEq)]
enum Ask { Deactivate, ResetMfa }

fn drawer(u: Value, me_id: String, admin: bool, can_pay: bool, managers: Vec<(String, String)>, close: Callback<()>, reload: Callback<()>) -> AnyView {
    let t = ui::toasts();
    let id = s(&u, "id");
    let name = s(&u, "name");
    let first = first_name(&name);
    let me_self = id == me_id;
    let active = b(&u, "active");
    let orig_role = s(&u, "role");
    let orig_mgr = os(&u, "managerId").unwrap_or_default();
    let orig_title = os(&u, "title").unwrap_or_default();
    let mgr_name0 = os(&u, "managerName");
    let role = RwSignal::new(orig_role.clone());
    let manager = RwSignal::new(orig_mgr.clone());
    let title = RwSignal::new(orig_title.clone());
    let pending = RwSignal::new(false);
    let ask = RwSignal::new(None::<Ask>);
    let (r0, m0, t0) = (orig_role.clone(), orig_mgr.clone(), orig_title.clone());
    let changed = move || role.get() != r0 || manager.get() != m0 || title.get().trim() != t0;

    // Escape closes (unless a confirm is open); focus goes to the first control and back where it was afterwards.
    let prev = document().active_element();
    let esc = window_event_listener(leptos::ev::keydown, move |e| if e.key() == "Escape" && ask.get_untracked().is_none() { close.run(()) });
    on_cleanup(move || {
        esc.remove();
        if let Some(el) = prev.and_then(|p| wasm_bindgen::JsCast::dyn_into::<web_sys::HtmlElement>(p).ok()) { let _ = el.focus(); }
    });
    let first_ref = NodeRef::<leptos::html::Button>::new();
    // The dialog may already be gone by the next frame (closed, or redrawn after a reload).
    request_animation_frame(move || { if let Some(el) = first_ref.try_get_untracked().flatten() { let _ = el.focus(); } });

    let save = {
        let (id, name, orig_role, orig_mgr, orig_title) = (id.clone(), name.clone(), orig_role.clone(), orig_mgr.clone(), orig_title.clone());
        move |_| {
            let (id, name, orig_role, orig_mgr, orig_title) = (id.clone(), name.clone(), orig_role.clone(), orig_mgr.clone(), orig_title.clone());
            let (r, m, tt) = (role.get_untracked(), manager.get_untracked(), title.get_untracked());
            pending.set(true);
            spawn_local(async move {
                let mut ok = true;
                if r != orig_role { ok = call(t, format!("/api/people/{id}/role"), json!({ "role": r })).await.is_some(); }
                // Members and Finance can't approve anyone, but anyone except owners can have an approving manager.
                if ok && r != "ADMIN" && m != orig_mgr {
                    ok = call(t, format!("/api/people/{id}/manager"), json!({ "managerId": if m.is_empty() { None } else { Some(m) } })).await.is_some();
                }
                if ok && tt.trim() != orig_title { ok = call(t, format!("/api/people/{id}/title"), json!({ "title": tt })).await.is_some(); }
                pending.try_set(false);
                if ok { t.success(format!("{name} updated")); close.run(()); }
                reload.run(());
            });
        }
    };
    let do_active = {
        let (id, name) = (id.clone(), name.clone());
        move || {
            let (id, name) = (id.clone(), name.clone());
            ask.set(None);
            pending.set(true);
            spawn_local(async move {
                if call(t, format!("/api/people/{id}/active"), json!({ "active": !active })).await.is_some() {
                    t.success(format!("{name} {}", if active { "deactivated" } else { "reactivated" }));
                    close.run(());
                }
                pending.try_set(false);
                reload.run(());
            });
        }
    };
    let do_reset = {
        let (id, name) = (id.clone(), name.clone());
        move || {
            let (id, name) = (id.clone(), name.clone());
            ask.set(None);
            pending.set(true);
            spawn_local(async move {
                if call(t, format!("/api/people/{id}/reset-mfa"), json!({})).await.is_some() { t.success(format!("2FA reset for {name}")); }
                pending.try_set(false);
                reload.run(());
            });
        }
    };
    let toggle_active = {
        let do_active = do_active.clone();
        move |_| if active { ask.set(Some(Ask::Deactivate)) } else { do_active() }
    };

    let head_sub = [os(&u, "title"), Some(s(&u, "email"))].into_iter().flatten().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ");
    let mfa = u["mfa"].as_bool();
    let optional = if orig_role == "MEMBER" { "optional for members" } else { "recommended" };
    let pay_rate = os(&u, "payRate").unwrap_or_else(|| "not set".into());
    let payee = u["payee"].as_object().map(|p| p.get("summary").and_then(|v| v.as_str()).unwrap_or("not added").to_string());
    // === wise === "Add bank details" for a person's pay (owners and Finance, Wise connected).
    let (payee_wise, payee_cur, uid) = (u["payee"]["wise"].as_bool().unwrap_or(false), u["payee"]["currency"].as_str().unwrap_or("GBP").to_string(), u["id"].as_str().unwrap_or_default().to_string());
    let mgrs = managers.clone();
    let (f1, f2) = (first.clone(), first.clone());
    let manager_help = move || {
        let m = manager.get();
        let mname = if m.is_empty() { None } else { mgrs.iter().find(|x| x.0 == m).map(|x| x.1.clone()).or(mgr_name0.clone()) };
        match mname {
            Some(n) => format!("{n} approves {f1}’s timesheets and time off. Shown in Times → Team."),
            None => format!("No manager: owners approve {f1}’s timesheets and time off."),
        }
    };
    let show_manager = admin || os(&u, "managerName").is_some();
    let manager_name_text = os(&u, "managerName").unwrap_or_default();
    let (n_dlg1, n_dlg2) = (name.clone(), name.clone());
    view! {
        <div class="fixed inset-0 z-[90] bg-black/60 backdrop-blur-[1px] grid place-items-center p-4 animate-[fade-in_.25s_ease-out]"
            on:mousedown=move |ev| if ev.target() == ev.current_target() { close.run(()) }>
            <div role="dialog" aria-modal="true" aria-labelledby="member-title"
                class="w-full max-w-[480px] max-h-[90vh] card shadow-2xl flex flex-col overflow-hidden animate-[modal-in_.45s_var(--ease-spring)]">
                <div class="flex items-start gap-3 p-6 pb-4">
                    <Avatar name=name.clone() size=40 photo=os(&u, "photo") />
                    <div class="flex-1 min-w-0">
                        <h2 id="member-title" class="text-base leading-[1.4] font-semibold">{name.clone()}{(!active).then(|| view! { <span class="tag-new ml-2 text-xs font-medium">"deactivated"</span> })}</h2>
                        <p class="text-xs leading-[1.5] text-muted truncate">{head_sub}</p>
                    </div>
                    <button type="button" node_ref=first_ref on:click=move |_| close.run(()) aria-label="Close" class="size-11 grid place-items-center rounded-full hover:bg-surface-2 -mr-3 -mt-2">
                        <Svg html=lucide(lucide::X, "size-4") />
                    </button>
                </div>
                <div class="flex-1 overflow-y-auto px-6 pb-6 flex flex-col gap-5">
                    <div>
                        <label class="label" for="md-role">"Role"</label>
                        {if admin {
                            let r0 = orig_role.clone();
                            view! {
                                <select id="md-role" class="input" disabled=move || pending.get() on:change=move |ev| role.set(event_target_value(&ev))>
                                    {ROLES.iter().map(|(v, l)| view! { <option value=*v selected=r0 == *v>{*l}</option> }).collect_view()}
                                </select>
                            }.into_any()
                        } else {
                            view! { <p id="md-role" class="text-sm">{role_label(&orig_role)}</p> }.into_any()
                        }}
                        <p class="text-xs leading-[1.5] text-muted mt-1.5">{move || role_help(&role.get())}</p>
                    </div>
                    {move || (role.get() != "ADMIN" && show_manager).then(|| {
                        let field = if admin {
                            let (m0, list) = (manager.get_untracked(), managers.clone());
                            view! {
                                <select id="md-mgr" class="input" disabled=move || pending.get() on:change=move |ev| manager.set(event_target_value(&ev))>
                                    <option value="" selected=m0.is_empty()>"No manager (owners approve)"</option>
                                    {list.into_iter().map(|(mid, mn)| { let sel = mid == m0; view! { <option value=mid selected=sel>{mn}</option> } }).collect_view()}
                                </select>
                            }.into_any()
                        } else {
                            view! { <p id="md-mgr" class="text-sm">{manager_name_text.clone()}</p> }.into_any()
                        };
                        let help = manager_help.clone();
                        view! {
                            <div>
                                <label class="label" for="md-mgr">"Manager"</label>
                                {field}
                                <p class="text-xs leading-[1.5] text-muted mt-1.5">{help}</p>
                            </div>
                        }
                    })}
                    <div>
                        <label class="label" for="md-title">"Job title"</label>
                        {if admin {
                            view! { <input id="md-title" class="input" maxlength="80" placeholder="e.g. Backend Engineer" prop:value=move || title.get()
                                disabled=move || pending.get() on:input=move |ev| title.set(event_target_value(&ev)) /> }.into_any()
                        } else {
                            view! { <p id="md-title" class="text-sm">{if orig_title.is_empty() { "—".to_string() } else { orig_title.clone() }}</p> }.into_any()
                        }}
                    </div>
                    {can_pay.then(|| view! {
                        <div class="flex items-center gap-3 text-xs leading-[1.5]">
                            <span class="flex-1 text-muted">{format!("Pay rate · {pay_rate}")}</span>
                            <a href="/finance?tab=payroll" class=LINK>"Change in Finance → Payroll"</a>
                        </div>
                    })}
                    {payee.filter(|_| can_pay).map(|p| view! {
                        <div class="flex flex-wrap items-center gap-x-3 gap-y-1 text-xs leading-[1.5]">
                            <span class="flex-1 min-w-0 text-muted break-words">{format!("Bank details for pay · {p}")}</span>
                            <crate::wise_ui::BankDetailsButton payee="staff" target=uid.clone() has=p != "not added" wise=payee_wise currency=payee_cur.clone() done=reload /> // === wise ===
                        </div>
                    })}
                    {mfa.map(|on| view! {
                        <div class="flex items-center gap-3 text-xs leading-[1.5]">
                            <span class="flex-1 text-muted">{format!("Two-factor authentication · {} ({optional})", if on { "on" } else { "off" })}</span>
                            {(admin && on && !me_self).then(|| view! {
                                <button type="button" class=LINK disabled=move || pending.get() on:click=move |_| ask.set(Some(Ask::ResetMfa))>"Reset 2FA"</button>
                            })}
                        </div>
                    })}
                    {(admin && !me_self).then(|| view! {
                        <section class="rounded-xl bg-surface-2 p-4 flex flex-col gap-2 mt-2" aria-labelledby="md-deact">
                            <h3 id="md-deact" class="text-sm font-semibold">{if active { "Deactivate account" } else { "Reactivate account" }}</h3>
                            <p class="text-xs leading-[1.5] text-muted">{if active {
                                format!("{f2} can’t sign in any more and their seat is freed. Their hours, timesheets, invoices and chat history are kept. You can reactivate them later.")
                            } else {
                                format!("{f2} can sign in again with their existing password.")
                            }}</p>
                            <button type="button" class=if active { "btn-secondary btn-sm self-start text-delayed" } else { "btn-secondary btn-sm self-start" }
                                disabled=move || pending.get() on:click=toggle_active.clone()>
                                {if active { format!("Deactivate {first}") } else { format!("Reactivate {first}") }}
                            </button>
                        </section>
                    })}
                </div>
                {admin.then(|| view! {
                    <div class="flex justify-end gap-3 p-6 pt-4 border-t border-line">
                        <button type="button" class="btn-ghost btn-sm" on:click=move |_| close.run(())>"Cancel"</button>
                        <button type="button" class="btn-primary btn-sm" disabled=move || pending.get() || !changed() on:click=save.clone()>
                            {move || if pending.get() { "Saving…" } else { "Save changes" }}
                        </button>
                    </div>
                })}
            </div>
        </div>
        {move || match ask.get() {
            Some(Ask::Deactivate) => {
                let f = do_active.clone();
                view! { <Confirm title=format!("Deactivate {n_dlg1}?") body="They're signed out everywhere immediately and can't sign in. Their work and history stay. You can reactivate them later."
                    confirm_label="Deactivate" danger=true on_confirm=Callback::new(move |_| f()) on_cancel=Callback::new(move |_| ask.set(None)) /> }.into_any()
            }
            Some(Ask::ResetMfa) => {
                let f = do_reset.clone();
                view! { <Confirm title=format!("Reset 2FA for {n_dlg2}?") body="Only do this if they lost their phone AND their recovery codes, and you've confirmed who they are (e.g. on a call). They're signed out everywhere and must set up 2FA again."
                    confirm_label="Reset 2FA" danger=true on_confirm=Callback::new(move |_| f()) on_cancel=Callback::new(move |_| ask.set(None)) /> }.into_any()
            }
            None => ().into_any(),
        }}
    }.into_any()
}

// ───────────── Invite teammates ─────────────

fn invite_panel(f: Invite, reload: Callback<()>) -> impl IntoView {
    let filled = move || f.rows.get().iter().filter(|r| !r.1.get().trim().is_empty()).count();
    let ready = move || { let rows = f.rows.get(); let fl: Vec<String> = rows.iter().map(|r| r.1.get()).filter(|e| !e.trim().is_empty()).collect(); !fl.is_empty() && fl.iter().all(|e| valid_email(e)) };
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        if !ready() || f.pending.get_untracked() { return; }
        let per = f.per_person.get_untracked();
        let shared = f.role.get_untracked();
        let rows: Vec<Value> = f.rows.get_untracked().iter().filter(|r| !r.1.get_untracked().trim().is_empty())
            .map(|r| json!({ "email": r.1.get_untracked().trim().to_lowercase(), "role": if per { r.2.get_untracked() } else { shared.clone() } })).collect();
        f.pending.set(true);
        spawn_local(async move {
            match api::post::<Value, _>("/api/invites", &json!({ "rows": rows })).await {
                Ok(v) => {
                    f.error.set(None);
                    f.ok.set(os(&v, "ok"));
                    f.links.set(v["links"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default());
                    f.reset();
                    reload.run(());
                }
                Err(e) if e.signed_out() => {}
                Err(e) => { f.ok.set(None); f.links.set(vec![]); f.error.set(Some(e.error)); }
            }
            f.pending.try_set(false);
        });
    };
    let toggle = move |ev: leptos::ev::Event| {
        let on = event_target_checked(&ev);
        f.per_person.set(on);
        if on { let r = f.role.get_untracked(); for row in f.rows.get_untracked() { row.2.set(r.clone()); } }
    };
    view! {
        <div class="card p-6 space-y-3">
            <h2 class="text-base leading-[1.4] font-semibold flex items-center gap-2"><span class="contents" inner_html=MAIL></span>"Invite teammates"</h2>
            <form on:submit=submit class="space-y-3" novalidate=true>
                <fieldset class="space-y-2">
                    <legend class="label">"Work emails"</legend>
                    <For each={move || f.rows.get().into_iter().enumerate().collect::<Vec<_>>()} key={|(i, r)| (*i, r.0)} children={move |(i, (rid, email, role))| view! {
                        <div class="flex items-center gap-2">
                            <input class="input flex-1 min-w-0" type="email" aria-label=format!("Work email {}", i + 1) placeholder="name@company.com" maxlength="254"
                                prop:value=move || email.get()
                                aria-invalid=move || { let e = email.get(); (!e.trim().is_empty() && !valid_email(&e)).then_some("true") }
                                on:input=move |ev| email.set(event_target_value(&ev))
                                on:paste=move |ev: leptos::ev::ClipboardEvent| {
                                    let text = ev.clipboard_data().and_then(|d| d.get_data("text").ok()).unwrap_or_default();
                                    let found = emails_in(&text);
                                    if found.len() < 2 { return; }
                                    ev.prevent_default();
                                    let my_role = role.get_untracked();
                                    let keep: Vec<_> = f.rows.get_untracked().into_iter().filter(|x| x.0 != rid && !x.1.get_untracked().trim().is_empty()).collect();
                                    let mut out = keep.clone();
                                    for m in found {
                                        let dup = out.iter().any(|k| k.1.get_untracked().eq_ignore_ascii_case(&m));
                                        if !dup { out.push(f.row(&m, &my_role)); }
                                    }
                                    out.truncate(MAX_INVITES);
                                    f.rows.set(out);
                                } />
                            {move || f.per_person.get().then(|| { let r0 = role.get_untracked(); view! {
                                <select class="input w-[118px] shrink-0" aria-label=format!("Role for email {}", i + 1) on:change=move |ev| role.set(event_target_value(&ev))>
                                    {ROLE_OPTIONS.iter().map(|(v, l)| view! { <option value=*v selected=r0 == *v>{*l}</option> }).collect_view()}
                                </select>
                            } })}
                            {move || (f.rows.get().len() > 1).then(|| view! {
                                <button type="button" aria-label=format!("Remove email {}", i + 1) class="size-11 -mr-2 shrink-0 grid place-items-center rounded-full text-muted hover:bg-surface-2 hover:text-fg"
                                    on:click=move |_| f.rows.update(|x| x.retain(|r| r.0 != rid))>
                                    <Svg html=lucide(lucide::X, "size-4") />
                                </button>
                            })}
                        </div>
                    }} />
                    {move || (f.rows.get().len() < MAX_INVITES).then(|| view! {
                        <button type="button" class="inline-flex items-center min-h-11 -my-1.5 text-sm font-semibold text-brand-text hover:underline"
                            on:click=move |_| { let r = f.role.get_untracked(); let row = f.row("", &r); f.rows.update(|x| x.push(row)); }>"+ Add another email"</button>
                    })}
                </fieldset>
                <p class="text-xs leading-[1.5] text-muted">"Paste a list of emails (one per line or separated by commas) to invite several people at once. "
                    {move || if f.per_person.get() { "Each person gets the role next to their email." } else { "Everyone gets the role below." }}</p>
                {move || (!f.per_person.get()).then(|| { let r0 = f.role.get_untracked(); view! {
                    <div>
                        <label class="label" for="inv-role">"Role"</label>
                        <select id="inv-role" class="input" on:change=move |ev| f.role.set(event_target_value(&ev))>
                            {ROLE_OPTIONS.iter().map(|(v, l)| view! { <option value=*v selected=r0 == *v>{*l}</option> }).collect_view()}
                        </select>
                    </div>
                } })}
                <label class="flex items-center gap-2 text-xs leading-[1.5] text-muted min-h-11 -my-2 cursor-pointer">
                    <input type="checkbox" class="size-4 accent-[#1268dc]" prop:checked=move || f.per_person.get() on:change=toggle />
                    "Set a different role for each person"
                </label>
                <button class="btn-primary w-full" disabled=move || f.pending.get() || !ready()>
                    {move || if f.pending.get() { "Sending…".to_string() } else if filled() > 1 { format!("Send {} invites", filled()) } else { "Send invite".to_string() }}
                </button>
            </form>
            {move || f.error.get().map(|e| view! { <p role="alert" class="text-sm text-delayed">{e}</p> })}
            {move || f.ok.get().map(|m| view! { <p role="status" class="text-sm text-delivered">{m}</p> })}
            {move || f.links.get().into_iter().map(|l| view! {
                <p class="text-xs rounded-lg bg-surface-2 p-2 break-all">"Dev mode (no SMTP): invitation link "<span class="font-mono">{l}</span></p>
            }).collect_view()}
            <p class="text-xs leading-[1.5] text-muted">"Invitation links are single-use, expire after 7 days, and only work for the invited address."</p>
        </div>
    }
}

fn pending_invites(invites: Vec<Value>, f: Invite, reload: Callback<()>) -> impl IntoView {
    let t = ui::toasts();
    let pending = RwSignal::new(false);
    view! {
        <div class="card p-6 space-y-2">
            <h2 class="text-base leading-[1.4] font-semibold">"Pending invites"</h2>
            <ul>
                {invites.into_iter().map(|i| {
                    let (id, email) = (s(&i, "id"), s(&i, "email"));
                    let label = ROLE_OPTIONS.iter().find(|r| r.0 == s(&i, "role")).map(|r| r.1.to_lowercase()).unwrap_or_else(|| s(&i, "role").to_lowercase());
                    let (id2, e1, e2) = (id.clone(), email.clone(), email.clone());
                    view! {
                        <li class="border-t border-line py-2 flex items-center gap-2">
                            <span class="flex-1 min-w-0 flex flex-col gap-0.5 py-1">
                                <span class="block text-sm leading-[1.5] truncate">{email.clone()}</span>
                                <span class="block text-xs leading-[1.5] text-muted">{format!("{label} · expires in {}", s(&i, "expiresIn"))}</span>
                            </span>
                            <button class="btn-ghost btn-sm" disabled=move || pending.get() aria-label=format!("Resend invitation to {email}")
                                on:click=move |_| {
                                    let (id, e) = (id.clone(), e1.clone());
                                    pending.set(true);
                                    spawn_local(async move {
                                        if let Some(v) = call(t, format!("/api/invites/{id}/resend"), json!({})).await {
                                            t.success(format!("New invitation sent to {e}"));
                                            let links: Vec<String> = v["links"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
                                            if !links.is_empty() { f.ok.set(None); f.error.set(None); f.links.set(links); }
                                            reload.run(());
                                        }
                                        pending.try_set(false);
                                    });
                                }>"Resend"</button>
                            <button class="btn-ghost btn-sm text-brand-text hover:text-brand-text" disabled=move || pending.get() aria-label=format!("Revoke invitation for {e2}")
                                on:click=move |_| {
                                    let id = id2.clone();
                                    pending.set(true);
                                    spawn_local(async move {
                                        if call(t, format!("/api/invites/{id}/revoke"), json!({})).await.is_some() { t.success("Invitation revoked"); }
                                        pending.try_set(false);
                                        reload.run(());
                                    });
                                }>"Revoke"</button>
                        </li>
                    }
                }).collect_view()}
            </ul>
        </div>
    }
}
