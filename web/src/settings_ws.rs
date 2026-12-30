//! Settings → workspace pages (owner only): Modules & integrations (ModulesClient.tsx), Integrations & API keys
//! (IntegrationsClient.tsx), API & MCP (McpClient.tsx), Roles & permissions (roles/page.tsx), Approval rules
//! (ApprovalRulesClient.tsx), Time tracking (TimeRulesClient.tsx), Audit log (audit/page.tsx) and Setup guide
//! (setup/page.tsx). Desktop layouts. Nothing here calls an outside service: Slack, connection tests and saving
//! integration keys say they aren't available in this version.
use crate::projects::Modal;
use crate::settings::{act, arr, b, header, load_error, owner_only, s, unsaved_bar, unsaved_guard, Sec, Toggle, LIST_GROUP, LIST_ROW};
use crate::settings_icons::{self as si, icon};
use crate::ui::{self, lucide, Confirm, Svg};
use crate::{api, Avatar};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::{use_navigate, use_query_map};
use serde_json::{json, Value};
use wasm_bindgen::{JsCast, JsValue};

pub(crate) type Data = LocalResource<Result<Value, api::ApiErr>>;

const MINUS: &str = r#"<path d="M5 12h14"/>"#;
const SHIELD_ALERT: &str = r#"<path d="M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1z"/><path d="M12 8v4"/><path d="M12 16h.01"/>"#;

/// Loads `path` and renders the page with the answer; a refused page goes back to Account & security.
pub(crate) fn load(path: &'static str, render: fn(Value, Data) -> AnyView) -> AnyView {
    let data: Data = api::resource(path);
    view! {
        // While loading: a placeholder in the shape of what comes.
        {move || data.get().is_none().then(|| view! { <div class="card p-6 flex flex-col gap-6"><crate::ui::SkelText lines=3 /><crate::ui::SkelText lines=4 /></div> })}
        {move || data.get().map(|r| match r {
            Ok(d) => render(d, data),
            Err(e) => load_error(e),
        })}
    }.into_any()
}

// ───────────── Shared bits ─────────────

/// A confirm dialog waiting to be answered (useFeedback().confirm).
#[derive(Clone)]
pub(crate) struct Ask { pub title: String, pub body: String, pub label: &'static str, pub danger: bool, pub then: Callback<()> }
pub(crate) fn ask_view(slot: RwSignal<Option<Ask>>) -> AnyView {
    view! {
        {move || slot.get().map(|a| {
            let then = a.then;
            view! {
                <Confirm title=a.title body=a.body confirm_label=a.label danger=a.danger
                    on_confirm=Callback::new(move |_| { slot.set(None); then.run(()); })
                    on_cancel=Callback::new(move |_| slot.set(None)) />
            }
        })}
    }.into_any()
}

pub(crate) fn copy_text(text: &str) {
    let get = |o: &JsValue, k: &str| js_sys::Reflect::get(o, &JsValue::from_str(k)).unwrap_or(JsValue::UNDEFINED);
    let nav = get(&window().into(), "navigator");
    let clip = get(&nav, "clipboard");
    let ok = match get(&clip, "writeText").dyn_into::<js_sys::Function>() { Ok(f) => f.call1(&clip, &JsValue::from_str(text)).is_ok(), Err(_) => false };
    if ok { crate::settings::tt().success("Copied.") } else { crate::settings::tt().error("Couldn't copy. Select the text and copy it.") }
}

fn copy_button(text: String, label: &'static str) -> AnyView {
    view! { <button type="button" class="btn-secondary btn-sm max-md:min-h-11" on:click=move |_| copy_text(&text)>{label}</button> }.into_any()
}

fn row_text(title: &'static str, sub: &'static str) -> AnyView {
    view! {
        <div class="flex-1 min-w-0">
            <p class="text-sm leading-[1.4] font-semibold">{title}</p>
            <p class="text-xs leading-[1.5] text-muted max-md:text-[13px]">{sub}</p>
        </div>
    }.into_any()
}

// ───────────── Modules & integrations ─────────────

fn mod_icon(k: &str) -> (&'static str, &'static str) {
    match k { "boards" => si::KANBAN_FILL, "time" => si::TIMER_FILL16, "contracts" => si::SIGNATURE_FILL, "invoicing" => si::FILE_CHECK_FILL, "notes" => si::NOTEBOOK_FILL, _ => si::NAV_CHAT }
}

#[allow(clippy::too_many_arguments)]
fn int_row(letter: &'static str, title: &'static str, sub: String, connected: bool, warn: bool, soon: bool, tag: Option<&'static str>, action: Option<AnyView>, children: AnyView) -> AnyView {
    view! {
        <div class=format!("{LIST_ROW} flex-col items-stretch gap-3")>
            <div class="flex items-center gap-3">
                <span class=format!("size-9 shrink-0 grid place-items-center rounded-lg bg-surface-2 text-xs font-medium {}", if soon { "text-faint" } else { "" }) aria-hidden="true">{letter}</span>
                <div class="flex-1 min-w-0 flex flex-col gap-0.5 leading-[1.5]">
                    <p class=format!("text-sm font-semibold {}", if soon { "text-muted" } else { "" })>{title}</p>
                    <p class="text-xs text-muted">{sub}</p>
                </div>
                {connected.then(|| view! { <span class="tag-done font-medium leading-[1.3] shrink-0">"Connected"</span> })}
                {warn.then(|| view! { <span class="tag-delayed font-medium leading-[1.3] shrink-0">"Needs attention"</span> })}
                {tag.map(|t| view! { <span class="tag-new font-medium leading-[1.3] shrink-0">{t}</span> })}
                {soon.then(|| view! { <span class="tag-new font-medium leading-[1.3] shrink-0">"Coming soon"</span> })}
                {action.map(|a| view! { <div class="shrink-0">{a}</div> })}
            </div>
            {children}
        </div>
    }.into_any()
}

fn panel(children: impl IntoView + 'static) -> AnyView {
    view! { <div class="ml-12 flex flex-col gap-3 pb-1 text-xs leading-[1.5] text-muted">{children}</div> }.into_any()
}

#[component]
pub fn Modules() -> impl IntoView { load("/api/settings/modules", modules_page) }

fn modules_page(d: Value, data: Data) -> AnyView {
    let modules = RwSignal::new(arr(&d, "modules"));
    let pending = RwSignal::new(false);
    let open = RwSignal::new(None::<&'static str>);
    let ask = RwSignal::new(None::<Ask>);
    let toggle_open = move |k: &'static str| open.update(|o| *o = if *o == Some(k) { None } else { Some(k) });
    let apply = move |key: String, label: String, on: bool| {
        let body = json!({ "key": key, "on": on });
        let set = move |v: bool| modules.update(|ms| for m in ms.iter_mut() { if m["key"].as_str() == Some(key.as_str()) { m["on"] = json!(v) } });
        set(on);
        pending.set(true);
        let msg = format!("{label} {} for everyone", if on { "on" } else { "off" });
        spawn_local(async move {
            if act("/api/settings/modules", &body, Some(&msg)).await.is_none() { set(!on); }
            pending.set(false);
        });
    };
    let toggle = move |m: Value, on: bool| {
        let (key, label) = (s(&m, "key"), s(&m, "label"));
        if on { apply(key, label, on); return; }
        let l2 = label.clone();
        ask.set(Some(Ask {
            title: format!("Switch off {label}?"),
            body: format!("{label} disappears for everyone, including links people saved. Nothing is deleted — switch it back on any time."),
            label: "Switch off", danger: true,
            then: Callback::new(move |_| apply(key.clone(), l2.clone(), false)),
        }));
    };
    let run = move |path: &'static str, body: Value| {
        pending.set(true);
        spawn_local(async move {
            if act(path, &body, None).await.is_some() { data.refetch(); }
            pending.set(false);
        });
    };

    let calendar = d["calendar"].clone();
    let cal_on = b(&calendar, "on");
    let feeds = calendar["feeds"].as_i64().unwrap_or(0);
    let slack = d["slack"].clone();
    let wise = d["wise"].clone();
    let wise_state = s(&wise, "state");
    let sso = d["sso"].clone();
    let assistant = d["assistant"].clone();
    let (a_on, a_ready) = (b(&assistant, "on"), b(&assistant, "ready"));
    let connected = [cal_on, slack.is_object(), wise_state == "connected", sso.is_object(), a_ready && a_on].iter().filter(|x| **x).count();
    let invoicing_on = arr(&d, "modules").iter().any(|m| s(m, "key") == "invoicing" && b(m, "on"));
    let desc = format!("{connected} connected{}", if b(&d, "emailConnected") { " · email delivery on" } else { "" });

    let module_rows = move || modules.get().into_iter().map(|m| {
        let (key, label) = (s(&m, "key"), s(&m, "label"));
        let available = b(&m, "available");
        let on = b(&m, "on");
        let m2 = m.clone();
        view! {
            <div class=format!("{LIST_ROW} py-4 {}", if available { "" } else { "opacity-70" })>
                <Svg html=icon(mod_icon(&key), "size-4 shrink-0 text-brand-text") />
                <div class="flex-1 min-w-0 flex flex-col gap-0.5 leading-[1.5]">
                    <p class="text-sm font-semibold flex items-center gap-2">{label.clone()}{(!available).then(|| view! { <span class="tag-new font-medium leading-[1.3]">"Coming soon"</span> })}</p>
                    <p class="text-xs text-muted">{s(&m, "desc")}</p>
                </div>
                <Toggle on=on disabled=Signal::derive(move || pending.get() || !available) label=format!("{label} module") on_change=Callback::new(move |v| toggle(m2.clone(), v)) />
            </div>
        }
    }).collect_view();

    // Calendar feed
    let cal_sub = if cal_on {
        format!("Works in Google Calendar, Outlook and Apple Calendar today · everyone subscribes from Account & security · {feeds} active {}", if feeds == 1 { "link" } else { "links" })
    } else { "The way to get due tasks and approved time off into Google Calendar, Outlook or Apple Calendar today (read-only .ics subscription)".to_string() };
    let cal_action = if cal_on {
        view! { <button class="btn-tonal btn-sm px-4" on:click=move |_| toggle_open("calendar") aria-expanded=move || (open.get() == Some("calendar")).to_string()>"Manage"</button> }.into_any()
    } else {
        view! { <button class="btn-secondary btn-sm px-4" disabled=move || pending.get() on:click=move |_| run("/api/settings/calendar-feeds", json!({ "on": true }))>"Turn on"</button> }.into_any()
    };
    let cal_panel = view! {
        {move || (open.get() == Some("calendar") && cal_on).then(|| panel(view! {
            <p>"Each person gets a private, read-only link with their own due tasks and time off. Links can be revoked one by one, or all at once by turning this off."</p>
            <button class="btn-secondary btn-sm px-4 self-start text-delayed" disabled=move || pending.get()
                on:click=move |_| ask.set(Some(Ask { title: "Turn off calendar feeds?".into(), body: "Every existing calendar link stops working. People can create a new one if you turn this back on.".into(), label: "Turn off", danger: true,
                    then: Callback::new(move |_| { open.set(None); run("/api/settings/calendar-feeds", json!({ "on": false })) }) }))>
                "Turn off and revoke all links"
            </button>
        }))}
    }.into_any();

    // Slack: connecting posts to Slack, so it isn't in this version; a saved connection can be disconnected.
    let slack_on = slack.is_object();
    let slack_sub = if slack_on {
        format!("Posting to the channel behind {} · connected by {}, {}", s(&slack, "hint"), s(&slack, "connectedBy"), ui::d_mmm_y(&s(&slack, "connectedAt")))
    } else { "Approvals and contract alerts in a Slack channel, through an incoming webhook".to_string() };
    let events = arr(&d, "slackEvents");
    let picked: Vec<String> = if slack_on { arr(&slack, "events").iter().filter_map(|e| e.as_str().map(String::from)).collect() } else { events.iter().map(|e| s(e, "key")).collect() };
    let slack_panel = view! {
        {move || (open.get() == Some("slack")).then(|| {
            let boxes = events.iter().map(|e| {
                let on = picked.contains(&s(e, "key"));
                view! {
                    <label class="flex items-center gap-2 min-h-11 cursor-not-allowed">
                        <input type="checkbox" class="size-4 accent-[#1268dc]" prop:checked=on disabled=true />
                        <span class="text-fg">{s(e, "label")}</span>
                    </label>
                }
            }).collect_view();
            panel(view! {
                {(!slack_on).then(|| view! {
                    <p>"In Slack, create an app with an "<span class="text-fg">"Incoming Webhook"</span>" for the channel you want (Slack → Apps → Incoming Webhooks), then paste its URL here. We post a test message before saving. The URL is stored encrypted and never shown again in full."</p>
                    <label class="flex flex-col gap-1">
                        <span class="text-xs font-medium text-fg">"Webhook URL"</span>
                        <input class="input" type="password" autocomplete="off" spellcheck="false" disabled=true placeholder="https://hooks.slack.com/services/…" />
                    </label>
                })}
                <fieldset class="flex flex-col gap-1">
                    <legend class="text-xs font-medium text-fg pb-1">"Send to Slack"</legend>
                    {boxes}
                    <p>"Direct messages, mentions and comments are never sent to Slack."</p>
                </fieldset>
                <p role="status" class="text-warning">{if slack_on { "Changing alerts and sending a test message aren’t available in this version." } else { "Slack isn’t connected in this version: connecting posts a test message to Slack, which this build doesn’t do." }}</p>
                <div class="flex flex-wrap gap-2">
                    {if slack_on {
                        view! {
                            <button class="btn-secondary btn-sm px-4 text-delayed" disabled=move || pending.get()
                                on:click=move |_| ask.set(Some(Ask { title: "Disconnect Slack?".into(), body: "Omnexiar stops posting to the channel and deletes the saved webhook.".into(), label: "Disconnect", danger: true,
                                    then: Callback::new(move |_| { open.set(None); run("/api/settings/slack/disconnect", json!({})) }) }))>
                                "Disconnect"
                            </button>
                        }.into_any()
                    } else {
                        view! { <button class="btn-primary btn-sm px-4" disabled=true>"Connect Slack"</button> }.into_any()
                    }}
                </div>
            })
        })}
    }.into_any();
    let slack_action = view! { <button class=format!("{} btn-sm px-4", if slack_on { "btn-tonal" } else { "btn-secondary" }) on:click=move |_| toggle_open("slack") aria-expanded=move || (open.get() == Some("slack")).to_string()>{if slack_on { "Manage" } else { "Connect" }}</button> }.into_any();

    // Wise
    let wise_sub = match wise_state.as_str() {
        "connected" => format!("{} · balances and payment matching on invoices", s(&wise, "name")),
        "error" => s(&wise, "reason"),
        _ => "Balances and payment matching on invoices · connects with a read-only API token on the server".into(),
    };
    let (wise_cls, wise_label) = if wise_state == "off" { ("btn-secondary btn-sm px-4", "Set up") } else { ("btn-tonal btn-sm px-4", "Manage") };
    let wise_action = view! { <A href="/settings/wise" attr:class=wise_cls>{wise_label}</A> }.into_any();

    // SSO
    let sso_on = sso.is_object();
    let sso_sub = if sso_on {
        let domains: Vec<String> = arr(&sso, "domains").iter().filter_map(|x| x.as_str().map(String::from)).collect();
        format!("{}{} · people with an Omnexiar account sign in with it", s(&sso, "name"), if domains.is_empty() { String::new() } else { format!(" · {}", domains.join(", ")) })
    } else { "Okta, Microsoft Entra ID or Google Workspace over OpenID Connect".into() };
    let sso_action = view! { <button class=format!("{} btn-sm px-4", if sso_on { "btn-tonal" } else { "btn-secondary" }) on:click=move |_| toggle_open("sso") aria-expanded=move || (open.get() == Some("sso")).to_string()>{if sso_on { "Details" } else { "Set up" }}</button> }.into_any();
    let sso_panel = view! {
        {move || (open.get() == Some("sso")).then(|| panel(view! {
            <p>"The identity provider address, client ID and client secret are saved in Integrations & API keys, so the secret never passes through the browser. "<A href="/settings/integrations#sso" attr:class="font-semibold text-brand hover:underline">"Set up in Integrations & API keys"</A></p>
            <p>"Redirect URL to register with your provider: "<span class="text-fg">"/api/auth/sso/callback"</span>" on your Omnexiar address. Sign-in stays invite-only — SSO signs in existing accounts with the same email."</p>
        }))}
    }.into_any();

    // Assistant
    let ai_action = if a_ready {
        view! { <Toggle on=a_on disabled=pending label="Ask Omnexiar for everyone" on_change=Callback::new(move |v: bool| run("/api/settings/assistant", json!({ "on": v }))) /> }.into_any()
    } else {
        view! { <A href="/settings/integrations#assistant" attr:class="btn-secondary btn-sm px-4">"Add an API key"</A> }.into_any()
    };
    let xero_sub = if invoicing_on { "Export invoices as a Xero import file (Finance → Export to Xero). Live sync is coming." } else { "Switch on Invoicing to export invoices as a Xero import file." };
    let xero_action = invoicing_on.then(|| view! { <a href="/api/invoices/export" class="btn-secondary btn-sm px-4" download>"Export CSV"</a> }.into_any());

    view! {
        {header("Modules & integrations", "Turn on only what you need and connect the tools your company already uses. Owner only.".into_any(), None)}
        {Sec::new("Modules").list().desc("Switched-off modules disappear for everyone").render(module_rows)}
        {Sec::new("Integrations").list().desc(desc).render(view! {
            <p class=LIST_GROUP>"Calendar"</p>
            {int_row("G", "Google Calendar", "Two-way sync with Times → Calendar. Until then, subscribe with the calendar feed below.".into(), false, false, true, None, None, ().into_any())}
            {int_row("O", "Outlook Calendar", "Microsoft 365 and Outlook.com calendars. Until then, subscribe with the calendar feed below.".into(), false, false, true, None, None, ().into_any())}
            {int_row("C", "Calendar feed (.ics)", cal_sub, cal_on, false, false, None, Some(cal_action), cal_panel)}
            <p class=LIST_GROUP>"Messaging"</p>
            {int_row("S", "Slack", slack_sub, slack_on, false, false, None, Some(slack_action), slack_panel)}
            <p class=LIST_GROUP>"Payments & accounting"</p>
            {int_row("S", "Stripe", "Card and bank debit on invoices into your own Stripe account.".into(), false, false, true, None, None, ().into_any())}
            {int_row("W", "Wise Business", wise_sub, wise_state == "connected", wise_state == "error", false, None, Some(wise_action), ().into_any())}
            {int_row("X", "Xero", xero_sub.into(), false, false, false, Some("CSV export"), xero_action, ().into_any())}
            {int_row("Q", "QuickBooks", "Send invoices and payments to QuickBooks Online.".into(), false, false, true, None, None, ().into_any())}
            <p class=LIST_GROUP>"Sign-in"</p>
            {int_row("S", "Single sign-on", sso_sub, sso_on, false, false, None, Some(sso_action), sso_panel)}
            <p class=LIST_GROUP>"AI"</p>
            {int_row("A", "Ask Omnexiar", "Answers questions and proposes changes that people confirm. It never acts on its own.".into(), a_ready && a_on, false, false, None, Some(ai_action), ().into_any())}
        })}
        {ask_view(ask)}
    }.into_any()
}

// ───────────── Integrations & API keys ─────────────

const GROUPS: [(&str, &str, &str); 5] = [
    ("assistant", "AI assistant", "Ask Omnexiar answers questions about each person's own work."),
    ("email", "Email", "Invoices, invites, reminders and sign-in emails are sent through this mail server."),
    ("wise", "Wise payments", "Reads balances and matches incoming payments to invoices. It never moves money."),
    ("push", "Push notifications", "Alerts in the browser and on iPhone."),
    ("sso", "Single sign-on", "Let people sign in with your identity provider."),
];
fn required(g: &str) -> &'static [&'static str] {
    match g { "assistant" => &["ANTHROPIC_API_KEY"], "email" => &["SMTP_URL"], "wise" => &["WISE_API_TOKEN"], "sso" => &["SSO_ISSUER", "SSO_CLIENT_ID", "SSO_CLIENT_SECRET"], _ => &[] }
}
fn model_label(m: &str) -> String {
    match m { "claude-opus-5-5" => "Claude Opus 5.5 (most capable)".into(), "claude-sonnet-5-5" => "Claude Sonnet 5.5 (faster, lower cost)".into(), _ => m.into() }
}
fn stat(list: &[Value], name: &str) -> Value { list.iter().find(|x| s(x, "name") == name).cloned().unwrap_or_else(|| json!({ "name": name, "source": "none" })) }

#[component]
pub fn Integrations() -> impl IntoView { load("/api/settings/integrations", integrations_page) }

fn integrations_page(d: Value, data: Data) -> AnyView {
    let statuses = StoredValue::new(arr(&d, "statuses"));
    let fields = StoredValue::new(arr(&d, "fields"));
    let mailboxes = arr(&d, "mailboxes");
    let src = move |name: &str| statuses.with_value(|l| s(&stat(l, name), "source"));
    let connected = move |g: &str| g == "push" || required(g).iter().all(|n| src(n) != "none");
    let dialog = RwSignal::new(None::<(&'static str, Value)>);
    let results = RwSignal::new(Vec::<(String, bool, String)>::new());
    let pending = RwSignal::new(false);
    let assistant = d["assistant"].clone();
    let model = RwSignal::new(s(&assistant, "model"));
    let a_on = RwSignal::new(b(&assistant, "on"));
    let key_set = src("ANTHROPIC_API_KEY") != "none";
    let a_ready = b(&assistant, "ready") || key_set;
    let models: Vec<String> = arr(&d, "models").iter().filter_map(|m| m.as_str().map(String::from)).collect();

    let row = move |f: Value| -> AnyView {
        let st = statuses.with_value(|l| stat(l, &s(&f, "name")));
        let source = s(&st, "source");
        let app = source == "app";
        let f_set = f.clone();
        let f_rm = f.clone();
        view! {
            <div class=format!("{LIST_ROW} max-md:flex-wrap max-md:gap-y-2")>
                <div class="flex-1 min-w-0 max-md:basis-full">
                    <p class="text-sm leading-[1.4] font-semibold break-words">{s(&f, "label")}</p>
                    <p class="text-xs leading-[1.5] text-muted max-md:text-[13px]">{s(&f, "help")}</p>
                </div>
                <div class="md:w-[240px] min-w-0 flex flex-col gap-1 items-start max-md:basis-full">
                    {match source.as_str() {
                        "app" => view! {
                            <div class="flex flex-wrap items-center gap-2 min-w-0 max-w-full">
                                {st["display"].as_str().map(|x| view! { <span class="font-mono text-[13px] break-all">{x.to_string()}</span> })}
                                <span class="tag-done">"Set here"</span>
                            </div>
                            {st["updatedAt"].as_str().map(|t| view! { <p class="text-xs leading-[1.5] text-muted">{format!("Changed {}{}", ui::d_mmm(t), st["updatedBy"].as_str().map(|n| format!(" by {n}")).unwrap_or_default())}</p> })}
                        }.into_any(),
                        "env" => view! {
                            <div class="flex flex-wrap items-center gap-2 min-w-0 max-w-full">
                                <span class="text-[13px] break-all">{st["display"].as_str().unwrap_or("Set on the server").to_string()}</span>
                                <span class="tag-progress">"Environment"</span>
                            </div>
                        }.into_any(),
                        _ => view! { <span class="text-[13px] text-muted">"Not set"</span> }.into_any(),
                    }}
                </div>
                <div class="shrink-0 flex items-center gap-2 max-md:basis-full">
                    <button type="button" class="btn-secondary btn-sm max-md:min-h-11" on:click=move |_| dialog.set(Some(("set", f_set.clone())))>{if app { "Replace" } else { "Set" }}</button>
                    {app.then(|| view! { <button type="button" class="btn-ghost btn-sm max-md:min-h-11" on:click=move |_| dialog.set(Some(("remove", f_rm.clone())))>"Remove"</button> })}
                </div>
            </div>
        }.into_any()
    };
    let rows_for = move |names: &[&str]| names.iter().filter_map(|n| fields.with_value(|fs| fs.iter().find(|f| s(f, "name") == *n).cloned())).map(row).collect_view();
    // Test connection (and, for email, a test email): the server contacts the service with the saved key.
    let testing = RwSignal::new(None::<(String, bool)>);
    let test = move |g: &'static str, send: bool| {
        if testing.get_untracked().is_some() { return; }
        testing.set(Some((g.to_string(), send)));
        results.update(|r| r.retain(|x| x.0 != g));
        spawn_local(async move {
            let res = if g == "email" {
                api::post::<Value, _>("/api/mail/test", &json!({ "sendTestEmail": send })).await
            } else {
                api::post::<Value, _>("/api/settings/integrations/test", &json!({ "group": g })).await
            };
            let (ok, text) = match res {
                Ok(v) => (true, v["ok"].as_str().unwrap_or("Connected.").to_string()),
                Err(e) if e.signed_out() => { testing.set(None); return; }
                Err(e) => (false, if e.error.is_empty() { "The test couldn't run. Try again.".to_string() } else { e.error }),
            };
            results.update(|r| { r.retain(|x| x.0 != g); r.push((g.to_string(), ok, text)); });
            testing.set(None);
        });
    };
    let busy_on = move |g: &'static str, send: bool| testing.with(|t| t.as_ref().is_some_and(|(x, s)| x == g && *s == send));
    let test_buttons = move |g: &'static str| view! {
        {(g == "email").then(|| view! {
            <button type="button" class="btn-secondary btn-sm max-md:hidden" disabled=move || testing.get().is_some() on:click=move |_| test("email", true)>
                {move || if busy_on("email", true) { "Sending…" } else { "Send me a test email" }}</button>
        })}
        <button type="button" class="btn-secondary btn-sm max-md:hidden" disabled=move || testing.get().is_some() on:click=move |_| test(g, false)>
            {move || if busy_on(g, false) { "Testing…" } else { "Test connection" }}</button>
    }.into_any();
    let result = move |g: &'static str| view! {
        {move || results.with(|r| r.iter().find(|x| x.0 == g).cloned()).map(|(_, ok, text)| view! {
            <p role="status" class=format!("py-3 text-[13px] leading-[1.5] {}", if ok { "text-done" } else { "text-delayed" })>{text}</p>
        })}
    }.into_any();

    let change_model = move |v: String| {
        let prev = model.get_untracked();
        model.set(v.clone());
        pending.set(true);
        spawn_local(async move {
            if act("/api/settings/integrations/model", &json!({ "model": v }), None).await.is_none() { model.set(prev); }
            pending.set(false);
        });
    };
    let switch = move |v: bool| {
        a_on.set(v);
        pending.set(true);
        spawn_local(async move {
            if act("/api/settings/assistant", &json!({ "on": v }), None).await.is_none() { a_on.set(!v); }
            pending.set(false);
        });
    };

    let sections = GROUPS.iter().map(|&(g, title, desc)| {
        let ok = connected(g);
        let body = match g {
            "assistant" => view! {
                {rows_for(&["ANTHROPIC_API_KEY"])}
                <div class=format!("{LIST_ROW} max-md:flex-wrap")>
                    <div class="flex-1 min-w-0">
                        <label for="assistant-model" class="text-sm leading-[1.4] font-semibold">"Model"</label>
                        <p class="text-xs leading-[1.5] text-muted max-md:text-[13px]">"Which Claude model answers questions."</p>
                    </div>
                    <select id="assistant-model" class="input max-md:h-12 md:w-[300px] max-md:w-full" disabled=move || pending.get() prop:value=move || model.get()
                        on:change=move |e| change_model(event_target_value(&e))>
                        {models.iter().map(|m| view! { <option value=m.clone() selected=*m == model.get_untracked()>{model_label(m)}</option> }).collect_view()}
                    </select>
                </div>
                <div class=LIST_ROW>
                    {row_text("On for everyone", if a_ready { "People see the Ask Omnexiar button." } else { "Add an API key to switch this on." })}
                    <Toggle on=Signal::derive(move || a_on.get() && a_ready) disabled=Signal::derive(move || pending.get() || !key_set) label="Ask Omnexiar for everyone" on_change=Callback::new(switch) />
                </div>
            }.into_any(),
            "email" => view! {
                {rows_for(&["SMTP_URL", "MAIL_FROM"])}
                {(!mailboxes.is_empty()).then(|| view! { <p class=LIST_GROUP>"Trading name mailboxes"</p> })}
                {mailboxes.iter().cloned().map(row).collect_view()}
            }.into_any(),
            "wise" => rows_for(&["WISE_API_TOKEN", "WISE_PRIVATE_KEY", "WISE_API_BASE"]).into_any(),
            "push" => view! {
                <div class=LIST_ROW>
                    {row_text("Browser push keys", "Created automatically. Nothing to do unless you want your own.")}
                    <span class="tag-done">"Created automatically"</span>
                </div>
                <details class="border-t border-line group">
                    <summary class="py-3.5 text-sm font-semibold cursor-pointer min-h-11 flex items-center">"Use my own keys"</summary>
                    <div>
                        {rows_for(&["VAPID_PUBLIC_KEY", "VAPID_PRIVATE_KEY", "VAPID_SUBJECT"])}
                        <p class="text-xs leading-[1.5] text-warning pb-3">"Changing these keys disconnects every browser that already turned notifications on."</p>
                        {rows_for(&["APNS_KEY_ID", "APNS_TEAM_ID", "APNS_KEY_P8", "APNS_BUNDLE_ID", "APNS_ENV"])}
                    </div>
                </details>
            }.into_any(),
            _ => view! {
                {rows_for(&["SSO_ISSUER", "SSO_CLIENT_ID", "SSO_CLIENT_SECRET", "SSO_PROVIDER_NAME", "SSO_DOMAINS"])}
                <p class="text-xs leading-[1.5] text-muted py-3 border-t border-line">"Register "<span class="text-fg">"/api/auth/sso/callback"</span>" on your Omnexiar address as the redirect URL at your provider. Sign-in stays invite-only."</p>
            }.into_any(),
        };
        let mut sec = Sec::new(title).list().desc(desc).id(g)
            .meta(view! { <span class=if ok { "tag-done" } else { "tag-new" }>{if ok { "Connected" } else { "Not set up" }}</span> });
        if g != "push" { sec = sec.action(test_buttons(g)); }
        sec.render(view! { {body} {(g != "push").then(|| result(g))} })
    }).collect_view();

    view! {
        {header("Integrations & API keys", "Keys are encrypted and never shown again after you save them. A key set here is used instead of the one in the server's environment.".into_any(), Some(owner_only()))}
        {sections}
        {move || dialog.get().map(|(kind, f)| {
            let close = Callback::new(move |_| dialog.set(None));
            let st = statuses.with_value(|l| stat(l, &s(&f, "name")));
            if kind == "set" { set_dialog(f, s(&st, "source"), close, data).into_any() } else { remove_dialog(f, b(&st, "envSet"), close, data).into_any() }
        })}
    }.into_any()
}

/// Set / Replace: the value is sent once, saved encrypted on the server, and never shown again.
fn set_dialog(f: Value, source: String, close: Callback<()>, data: Data) -> impl IntoView {
    let title = format!("{} {}", if source == "app" { "Replace" } else { "Set" }, s(&f, "label"));
    let name = s(&f, "name");
    let label = s(&f, "label");
    let secret = b(&f, "secret");
    let multiline = b(&f, "multiline");
    let options: Vec<String> = f["options"].as_array().map(|a| a.iter().filter_map(|o| o.as_str().map(String::from)).collect()).unwrap_or_default();
    let value = RwSignal::new(options.first().cloned().unwrap_or_default());
    let password = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let submit = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        if busy.get_untracked() { return; }
        busy.set(true);
        error.set(None);
        let body = json!({ "name": name, "value": value.get_untracked(), "password": password.get_untracked() });
        spawn_local(async move {
            match api::post::<Value, _>("/api/settings/integrations/set", &body).await {
                Ok(v) => { crate::settings::tt().success(v["ok"].as_str().unwrap_or("Saved.").to_string()); close.run(()); data.refetch(); }
                Err(e) if e.signed_out() => {}
                Err(e) => error.set(Some(e.error)),
            }
            busy.set(false);
        });
    };
    let field = if !options.is_empty() {
        view! {
            <select id="ik-value" class="input max-md:h-12" prop:value=move || value.get() on:change=move |e| value.set(event_target_value(&e))>
                {options.into_iter().map(|o| view! { <option value=o.clone()>{o.clone()}</option> }).collect_view()}
            </select>
        }.into_any()
    } else if multiline {
        view! {
            <textarea id="ik-value" class="input min-h-32 py-2 font-mono text-xs" spellcheck="false" autocomplete="off"
                prop:value=move || value.get() on:input=move |e| value.set(event_target_value(&e))></textarea>
        }.into_any()
    } else {
        view! {
            <input id="ik-value" class="input max-md:h-12" type=if secret { "password" } else { "text" } spellcheck="false" autocomplete="off"
                prop:value=move || value.get() on:input=move |e| value.set(event_target_value(&e)) />
        }.into_any()
    };
    view! {
        <Modal title=title description=s(&f, "help") size="520" close=close>
            <form on:submit=submit class="flex flex-col gap-4">
                <div class="flex flex-col gap-1.5">
                    <label for="ik-value" class="label">{label}</label>
                    {field}
                    {secret.then(|| view! { <p class="text-xs leading-[1.5] text-muted">"Saved encrypted. After saving, only the last 4 characters are shown."</p> })}
                </div>
                <div class="flex flex-col gap-1.5">
                    <label for="ik-pw" class="label">"Your password"</label>
                    <input id="ik-pw" class="input max-md:h-12" type="password" autocomplete="current-password" prop:value=move || password.get()
                        on:input=move |e| password.set(event_target_value(&e)) aria-invalid=move || error.get().is_some().to_string() aria-describedby="ik-pw-help" />
                    <p id="ik-pw-help" class="text-xs leading-[1.5] text-muted">"Confirms it’s you. Keys can redirect email and sign-in."</p>
                    {move || error.get().map(|e| view! { <p role="alert" class="text-xs leading-[1.5] text-delayed">{e}</p> })}
                </div>
                <div class="flex flex-wrap justify-end gap-2 pt-1 max-md:flex-col-reverse">
                    <button type="button" class="btn-secondary" on:click=move |_| close.run(())>"Cancel"</button>
                    <button type="submit" class="btn-primary" disabled=move || busy.get() || password.get().is_empty() || value.get().trim().is_empty()>{move || if busy.get() { "Saving…" } else { "Save" }}</button>
                </div>
            </form>
        </Modal>
    }
}

fn remove_dialog(f: Value, env: bool, close: Callback<()>, data: Data) -> impl IntoView {
    let label = s(&f, "label");
    let name = s(&f, "name");
    let password = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let desc = format!("{label} will be removed from Omnexiar. {}", if env { "The server's own value will be used again." } else { "This integration stops working until you add a new one." });
    let submit = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        if busy.get_untracked() { return; }
        busy.set(true);
        error.set(None);
        let body = json!({ "name": name, "password": password.get_untracked() });
        spawn_local(async move {
            match api::post::<Value, _>("/api/settings/integrations/remove", &body).await {
                Ok(v) => { crate::settings::tt().success(v["ok"].as_str().unwrap_or("Removed.").to_string()); close.run(()); data.refetch(); }
                Err(e) if e.signed_out() => {}
                Err(e) => error.set(Some(e.error)),
            }
            busy.set(false);
        });
    };
    view! {
        <Modal title=format!("Remove {label}") description=desc size="520" close=close>
            <form on:submit=submit class="flex flex-col gap-4">
                <div class="flex flex-col gap-1.5">
                    <label for="ik-pw" class="label">"Your password"</label>
                    <input id="ik-pw" class="input max-md:h-12" type="password" autocomplete="current-password" prop:value=move || password.get()
                        on:input=move |e| password.set(event_target_value(&e)) aria-invalid=move || error.get().is_some().to_string() aria-describedby="ik-pw-help" />
                    <p id="ik-pw-help" class="text-xs leading-[1.5] text-muted">"Confirms it’s you. Keys can redirect email and sign-in."</p>
                    {move || error.get().map(|e| view! { <p role="alert" class="text-xs leading-[1.5] text-delayed">{e}</p> })}
                </div>
                <div class="flex flex-wrap justify-end gap-2 pt-1 max-md:flex-col-reverse">
                    <button type="button" class="btn-secondary" on:click=move |_| close.run(())>"Cancel"</button>
                    <button type="submit" class="btn-danger" disabled=move || busy.get() || password.get().is_empty()>{move || if busy.get() { "Removing…" } else { "Remove" }}</button>
                </div>
            </form>
        </Modal>
    }
}

// ───────────── API & MCP ─────────────

const SCOPES: [(&str, &str, &str, bool, bool); 8] = [
    ("read", "Read work data", "Boards, tasks, hours, timesheets, time off, people's names, automations and workspace settings. Always included.", false, true),
    ("read:contracts", "Read contracts", "Contract titles, status and signing progress; contract templates.", false, false),
    ("read:finance", "Read finance", "Invoices (number, client, status, total) and the client list. Never pay rates.", false, false),
    ("write:tasks", "Create and change tasks", "Create tasks with all their card fields and change existing ones.", true, false),
    ("write:automations", "Change automations", "Create board automations and switch them on or off.", true, false),
    ("write:templates", "Create templates", "Create board templates, draft contract templates and notes.", true, false),
    ("write:onboarding", "Onboard clients", "Create clients, add their people, draft or send contracts from templates, send portal invitations. This sends email.", true, false),
    ("write:settings", "Change workspace settings", "Switch modules, change approval and time-tracking rules, company name and timezone.", true, false),
];
const MCP_NEVER: [&str; 5] = ["Delete anything", "Read or change API keys and other secrets", "See pay rates, salaries or payroll", "Change roles, people or permissions", "Create, change, send or pay invoices"];
fn scope_label(k: &str) -> String { SCOPES.iter().find(|x| x.0 == k).map(|x| x.1.to_string()).unwrap_or_else(|| k.to_string()) }
fn is_write(k: &str) -> bool { SCOPES.iter().find(|x| x.0 == k).is_some_and(|x| x.3) }
fn ago_long(iso: &str) -> String {
    let secs = ((js_sys::Date::now() - ui::ms(iso)) / 1000.0).round().max(0.0) as i64;
    if secs < 60 { return "just now".into(); }
    let m = secs / 60;
    if m < 60 { return format!("{m} {} ago", if m == 1 { "minute" } else { "minutes" }); }
    let h = m / 60;
    if h < 48 { return format!("{h} {} ago", if h == 1 { "hour" } else { "hours" }); }
    format!("{} days ago", h / 24)
}

fn snippets(url: &str, token: &str) -> Vec<(&'static str, String)> {
    vec![
        ("Claude Code (terminal)", format!("claude mcp add --transport http omnexiar {url} --header \"Authorization: Bearer {token}\"")),
        ("Claude Code (project file .mcp.json, token kept in an environment variable)",
            serde_json::to_string_pretty(&json!({ "mcpServers": { "omnexiar": { "type": "http", "url": url, "headers": { "Authorization": "Bearer ${OMNEXIAR_MCP_TOKEN}" } } } })).unwrap_or_default()),
        ("Claude Desktop (claude_desktop_config.json, through the mcp-remote bridge)",
            serde_json::to_string_pretty(&json!({ "mcpServers": { "omnexiar": { "command": "npx", "args": ["-y", "mcp-remote", url, "--header", "Authorization:${OMNEXIAR_AUTH}"], "env": { "OMNEXIAR_AUTH": format!("Bearer {token}") } } } })).unwrap_or_default()),
    ]
}
fn snippets_view(url: &str, token: &str) -> AnyView {
    let items = snippets(url, token).into_iter().map(|(title, code)| view! {
        <div class="flex flex-col gap-1.5 min-w-0">
            <div class="flex items-center justify-between gap-3">
                <p class="text-[13px] leading-[1.4] font-semibold">{title}</p>
                {copy_button(code.clone(), "Copy")}
            </div>
            <pre class="rounded-lg bg-bg border border-line p-3 text-xs leading-[1.5] font-mono overflow-x-auto whitespace-pre-wrap break-all">{code}</pre>
        </div>
    }).collect_view();
    view! { <div class="flex flex-col gap-4">{items}</div> }.into_any()
}

#[component]
pub fn Api() -> impl IntoView { load("/api/settings/mcp", mcp_page) }

fn mcp_page(d: Value, data: Data) -> AnyView {
    let on = RwSignal::new(b(&d, "on"));
    let busy = RwSignal::new(false);
    let creating = RwSignal::new(false);
    let created = RwSignal::new(None::<String>);
    let ask = RwSignal::new(None::<Ask>);
    let url = s(&d, "url");
    let apply = move |v: bool| {
        busy.set(true);
        on.set(v);
        spawn_local(async move {
            if act("/api/settings/mcp", &json!({ "on": v }), None).await.is_none() { on.set(!v); }
            busy.set(false);
        });
    };
    let toggle = Callback::new(move |v: bool| {
        if busy.get_untracked() { return; }
        if v {
            ask.set(Some(Ask { title: "Switch on the MCP server?".into(), body: "Tools outside Omnexiar will be able to connect with a token you create. You can switch it off at any time.".into(), label: "Switch on", danger: false, then: Callback::new(move |_| apply(true)) }));
        } else { apply(false); }
    });
    let tokens = arr(&d, "tokens");
    let token_rows = tokens.iter().map(|t| {
        let (id, name, status) = (s(t, "id"), s(t, "name"), s(t, "status"));
        let used = match t["lastUsedAt"].as_str() {
            Some(at) => format!("Last used {}{}", ago_long(at), t["lastUsedIp"].as_str().filter(|ip| *ip != "unknown").map(|ip| format!(" from {ip}")).unwrap_or_default()),
            None => "Never used".into(),
        };
        let when = if status == "revoked" { format!("Revoked {}", ui::d_mmm_y(&s(t, "revokedAt"))) } else { format!("{} {}", if status == "expired" { "Expired" } else { "Expires" }, ui::d_mmm_y(&s(t, "expiresAt"))) };
        let meta = format!("Created {} by {} · {when} · {used}", ui::d_mmm_y(&s(t, "createdAt")), s(t, "owner"));
        let scopes = arr(t, "scopes").iter().filter_map(|x| x.as_str().map(String::from)).map(|k| view! { <span class=if is_write(&k) { "tag-warning" } else { "tag-neutral" }>{scope_label(&k)}</span> }).collect_view();
        let n2 = name.clone();
        let revoke = move |_| {
            let id = id.clone();
            ask.set(Some(Ask { title: format!("Revoke “{n2}”?"), body: "Anything using this token stops working straight away. This can't be undone.".into(), label: "Revoke", danger: true,
                then: Callback::new(move |_| { let id = id.clone(); spawn_local(async move { if act(&format!("/api/settings/mcp/tokens/{id}/revoke"), &json!({}), Some("Token revoked.")).await.is_some() { data.refetch(); } }); }) }));
        };
        view! {
            <div class=format!("{LIST_ROW} max-md:flex-wrap max-md:gap-y-2")>
                <div class="flex-1 min-w-0 flex flex-col gap-1.5 max-md:basis-full">
                    <div class="flex flex-wrap items-baseline gap-x-2">
                        <p class="text-sm leading-[1.4] font-semibold break-words">{name.clone()}</p>
                        <span class="font-mono text-xs text-muted">{format!("{}…", s(t, "prefix"))}</span>
                    </div>
                    <div class="flex flex-wrap gap-1.5">{scopes}</div>
                    <p class="text-xs leading-[1.5] text-muted max-md:text-[13px]">{meta}</p>
                </div>
                <div class="shrink-0 flex items-center gap-2">
                    <span class=if status == "active" { "tag-done" } else { "tag-neutral" }>{match status.as_str() { "active" => "Active", "expired" => "Expired", _ => "Revoked" }}</span>
                    {(status == "active").then(|| view! { <button type="button" class="btn-ghost btn-sm max-md:min-h-11" on:click=revoke>"Revoke"</button> })}
                </div>
            </div>
        }.into_any()
    }).collect_view();
    let url2 = url.clone();
    let url3 = url.clone();
    view! {
        {header("API & MCP", "Let Claude Desktop or Claude Code work with this workspace through the Model Context Protocol. Access is limited by the rules below.".into_any(), Some(owner_only()))}
        {Sec::new("MCP server").list().desc("Off until you switch it on.").render(view! {
            <div class=LIST_ROW>
                <div class="flex-1 min-w-0">
                    <label class="text-sm leading-[1.4] font-semibold">"MCP server"</label>
                    <p class="text-xs leading-[1.5] text-muted max-md:text-[13px]">{move || if on.get() { "On. Tokens can connect." } else { "Off. Nothing can connect." }}</p>
                </div>
                <Toggle on=on disabled=busy label="MCP server" on_change=toggle />
            </div>
            <div class=format!("{LIST_ROW} max-md:flex-wrap max-md:gap-y-2")>
                <div class="flex-1 min-w-0 max-md:basis-full">
                    <p class="text-sm leading-[1.4] font-semibold">"Server URL"</p>
                    <p class="font-mono text-[13px] leading-[1.5] break-all">{url.clone()}</p>
                </div>
                {copy_button(url.clone(), "Copy")}
            </div>
            <div class="grid md:grid-cols-2 gap-6 py-4 border-t border-line">
                <div>
                    <h3 class="text-sm font-semibold mb-2">"What a token can do"</h3>
                    <ul class="text-[13px] leading-[1.6] text-muted list-disc pl-5">
                        <li>"Read by default. Writing is switched on per area when you create the token."</li>
                        <li>"Acts as you, with your permissions."</li>
                        <li>"60 tool calls a minute."</li>
                        <li>"Every call is in the audit log."</li>
                    </ul>
                </div>
                <div>
                    <h3 class="text-sm font-semibold mb-2">"What no token can do"</h3>
                    <ul class="text-[13px] leading-[1.6] text-muted list-disc pl-5">{MCP_NEVER.iter().map(|l| view! { <li>{*l}</li> }).collect_view()}</ul>
                </div>
            </div>
        })}
        {Sec::new("Access tokens").list()
            .action(view! { <button type="button" class="btn-primary btn-sm px-4 max-md:min-h-11" disabled=move || !on.get() title=move || (!on.get()).then_some("Switch the MCP server on first") on:click=move |_| creating.set(true)>"New token"</button> })
            .render(view! {
                {tokens.is_empty().then(|| view! { <p class="py-4 text-sm text-muted">"No tokens yet. Create one to connect Claude."</p> })}
                {token_rows}
            })}
        {Sec::new("How to connect").desc("Create a token, then use one of these. Replace the placeholder with your token.").render(view! {
            {snippets_view(&url2, "<your token>")}
            <p class="text-xs leading-[1.5] text-muted pt-4">"Full guide: "<A href="/help/mcp-server" attr:class="text-brand-text underline underline-offset-2">"Help → MCP server"</A>"."</p>
        })}
        {move || creating.get().then(|| new_token_dialog(Callback::new(move |_| creating.set(false)), Callback::new(move |t: String| { creating.set(false); created.set(Some(t)); crate::settings::tt().success("Token created."); })))}
        {move || created.get().map(|t| {
            let url = url3.clone();
            view! {
                <Modal title="Copy your token now" description="This is the only time it is shown.".to_string() size="560" close=Callback::new(|_| {})>
                    <div class="flex flex-col gap-4">
                        <div class="flex flex-col gap-1.5">
                            <label for="mcp-token" class="label">"Your token"</label>
                            <div class="flex items-center gap-2">
                                <input id="mcp-token" readonly class="input font-mono text-xs max-md:h-12 flex-1 min-w-0" prop:value=t.clone()
                                    on:focus=move |e| { if let Some(i) = e.target().and_then(|t| t.dyn_into::<web_sys::HtmlInputElement>().ok()) { i.select(); } } />
                                {copy_button(t.clone(), "Copy")}
                            </div>
                        </div>
                        {snippets_view(&url, &t)}
                        <div class="flex flex-wrap justify-end gap-2 pt-1"><button type="button" class="btn-primary" on:click=move |_| { created.set(None); data.refetch(); }>"I’ve copied it"</button></div>
                    </div>
                </Modal>
            }
        })}
        {ask_view(ask)}
    }.into_any()
}

fn new_token_dialog(close: Callback<()>, done: Callback<String>) -> AnyView {
    let name = RwSignal::new(String::new());
    let days = RwSignal::new(90i64);
    let scopes = RwSignal::new(vec!["read".to_string()]);
    let password = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let pw_error = Signal::derive(move || error.get().filter(|e| e == "That password isn't right." || e.starts_with("Too many")));
    let other_error = Signal::derive(move || if pw_error.get().is_some() { None } else { error.get() });
    let any_write = Signal::derive(move || scopes.with(|x| x.iter().any(|k| is_write(k))));
    let submit = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        if busy.get_untracked() { return; }
        busy.set(true);
        error.set(None);
        let body = json!({ "name": name.get_untracked(), "expiresInDays": days.get_untracked(), "scopes": scopes.get_untracked(), "password": password.get_untracked() });
        spawn_local(async move {
            match api::post::<Value, _>("/api/settings/mcp/tokens", &body).await {
                Ok(v) => match v["token"].as_str() { Some(t) => done.run(t.to_string()), None => error.set(Some("Something went wrong.".into())) },
                Err(e) if e.signed_out() => {}
                Err(e) => error.set(Some(e.error)),
            }
            busy.set(false);
        });
    };
    let boxes = move |write: bool| SCOPES.iter().filter(|x| x.3 == write).map(|&(key, label, desc, _, locked)| view! {
        <label class="flex items-start gap-3 py-2 min-h-11 cursor-pointer">
            <input type="checkbox" class="mt-1 size-4 shrink-0" prop:checked=move || scopes.with(|x| x.iter().any(|k| k == key)) disabled=locked
                on:change=move |_| scopes.update(|x| if let Some(i) = x.iter().position(|k| k == key) { x.remove(i); } else { x.push(key.to_string()); }) />
            <span class="min-w-0">
                <span class="block text-sm leading-[1.4] font-semibold">{label}{locked.then(|| view! { <span class="ml-2 text-xs font-normal text-muted">"Always included"</span> })}</span>
                <span class="block text-xs leading-[1.5] text-muted">{desc}</span>
            </span>
        </label>
    }).collect_view();
    view! {
        <Modal title="New token" description="Choose what this token may do.".to_string() size="560" close=close>
            <form on:submit=submit class="flex flex-col gap-4">
                <div class="flex flex-col gap-1.5">
                    <label for="mcp-name" class="label">"Name"</label>
                    <input id="mcp-name" class="input max-md:h-12" maxlength="60" placeholder="Claude Code on my laptop" autocomplete="off" prop:value=move || name.get() on:input=move |e| name.set(event_target_value(&e)) />
                </div>
                <div class="flex flex-col gap-1.5">
                    <label for="mcp-days" class="label">"Expires"</label>
                    <select id="mcp-days" class="input max-md:h-12" on:change=move |e| days.set(event_target_value(&e).parse().unwrap_or(90))>
                        {[30i64, 90, 365].into_iter().map(|n| view! { <option value=n.to_string() selected=n == 90>{format!("{}{}", if n == 365 { "1 year".to_string() } else { format!("{n} days") }, if n == 90 { " (default)" } else { "" })}</option> }).collect_view()}
                    </select>
                </div>
                <fieldset class="flex flex-col">
                    <legend class="label mb-1">"Access"</legend>
                    {boxes(false)}
                    <div class="border-t border-line my-2"></div>
                    <p class="text-[13px] font-semibold pt-1">"Allow changes (optional)"</p>
                    {boxes(true)}
                </fieldset>
                {move || any_write.get().then(|| view! { <p role="status" class="text-[13px] leading-[1.5] text-warning">"This token will be able to change your workspace without asking you first. The tool you connect is responsible for asking."</p> })}
                <div class="flex flex-col gap-1.5">
                    <label for="mcp-pw" class="label">"Your password"</label>
                    <input id="mcp-pw" class="input max-md:h-12" type="password" autocomplete="current-password" prop:value=move || password.get() on:input=move |e| password.set(event_target_value(&e)) aria-invalid=move || pw_error.get().is_some().to_string() />
                    {move || pw_error.get().map(|e| view! { <p role="alert" class="text-xs leading-[1.5] text-delayed">{e}</p> })}
                </div>
                {move || other_error.get().map(|e| view! { <p role="alert" class="text-xs leading-[1.5] text-delayed">{e}</p> })}
                <div class="flex flex-wrap justify-end gap-2 pt-1 max-md:flex-col-reverse">
                    <button type="button" class="btn-secondary" on:click=move |_| close.run(())>"Cancel"</button>
                    <button type="submit" class="btn-primary" disabled=move || busy.get() || name.get().trim().chars().count() < 3 || password.get().is_empty()>{move || if busy.get() { "Creating…" } else { "Create token" }}</button>
                </div>
            </form>
        </Modal>
    }.into_any()
}

// ───────────── Roles & permissions ─────────────

#[derive(Clone)]
enum Perm { Yes, No, Text(String) }
fn tx(x: &str) -> Perm { Perm::Text(x.to_string()) }

#[component]
pub fn Roles() -> impl IntoView { load("/api/settings/roles", roles_page) }

fn roles_page(d: Value, _data: Data) -> AnyView {
    use Perm::{No, Yes};
    let n = |r: &str| d["counts"][r].as_i64().unwrap_or(0);
    let total: i64 = d["counts"].as_object().map(|o| o.values().filter_map(|v| v.as_i64()).sum()).unwrap_or(0);
    let approve = if s(&d, "approver") == "ADMIN" { No } else { tx("Own team") };
    let mfa: Vec<bool> = arr(&d, "mfa").iter().map(|v| v.as_bool().unwrap_or(false)).collect();
    let mc = |i: usize| tx(if mfa.get(i).copied().unwrap_or(false) { "Required" } else { "Optional" });
    let modules = d["modules"].clone();
    let on = |m: &str| m.is_empty() || modules[m].as_bool() != Some(false);
    let ai = "Ask & confirm changes";
    let raw: Vec<(&str, Vec<(&str, [Perm; 5], &str)>)> = vec![
        ("People & time", vec![
            ("See who is working now", [tx("Everyone"), tx("Own team"), No, No, No], "time"),
            ("Approve timesheets", [tx("Everyone"), approve, No, No, No], "time"),
            ("Approve time off", [tx("Everyone"), tx("Own team"), No, No, No], "time"),
            ("Set hourly rates & see pay", [Yes, No, Yes, No, No], "time"),
            ("Close pay periods & export payroll", [Yes, No, Yes, No, No], "time"),
            ("Invite people, change roles, deactivate", [Yes, No, No, No, No], ""),
            ("See People (members, clients, contractors)", [Yes, tx("Members & clients"), Yes, No, No], ""),
            ("Claim expenses & add own bank details", [Yes, Yes, Yes, tx("Not contractors"), No], ""),
            ("Approve & pay expense claims and contractor invoices", [Yes, No, Yes, No, No], ""),
        ]),
        ("Work", vec![
            ("Create boards & tasks", [Yes, Yes, Yes, Yes, No], "boards"),
            ("Edit or archive any board", [Yes, Yes, tx("Own boards"), tx("Own boards"), No], "boards"),
        ]),
        ("Contracts", vec![
            ("Create, send, sign & seal contracts", [Yes, No, No, No, No], "contracts"),
            ("View contracts", [Yes, Yes, tx("Shared with them"), tx("Shared with them"), tx("Sign only")], "contracts"),
            ("Approve deliverables & pay invoices", [No, No, No, No, Yes], ""),
        ]),
        ("Notes", vec![
            ("Create pages & spaces", [Yes, Yes, Yes, Yes, No], "notes"),
            ("Open pages shared with them", [tx("Every shared page"), tx("As shared"), tx("As shared"), tx("As shared"), No], "notes"),
            ("Read someone else’s private space", [No, No, No, No, No], "notes"),
        ]),
        ("Client portal", vec![
            ("Invite clients & choose what they see", [Yes, Yes, No, No, No], ""),
            ("See shared boards’ progress", [Yes, Yes, Yes, Yes, tx("Shared only")], "boards"),
            ("Chat", [Yes, Yes, Yes, Yes, tx("Shared channels")], "chat"),
        ]),
        ("Workspace", vec![
            ("Company timezone, modules, integrations", [Yes, No, No, No, No], ""),
            ("Roles, approval rules & audit log", [Yes, No, No, No, No], ""),
            ("Ask Omnexiar (AI assistant)", [tx(ai), tx(ai), tx(ai), tx(ai), No], ""),
            ("Create API & MCP tokens", [Yes, No, No, No, No], ""),
            ("Two-factor authentication", [mc(0), mc(1), mc(2), mc(3), tx("Email code to sign")], ""),
        ]),
    ];
    let groups: Vec<(&str, Vec<(&str, [Perm; 5])>)> = raw.into_iter()
        .map(|(g, rows)| (g, rows.into_iter().filter(|r| on(r.2)).map(|r| (r.0, r.1)).collect::<Vec<_>>()))
        .filter(|g| !g.1.is_empty()).collect();
    let roles = [("Owner", n("ADMIN").to_string()), ("Manager", n("MANAGER").to_string()), ("Finance", n("FINANCE").to_string()), ("Member", n("MEMBER").to_string()), ("Client", format!("portal · {}", n("CLIENT")))];
    let cell = |c: &Perm| match c {
        Yes => view! { <img src="/brand/icons/check-circle-fill.svg" alt="Yes" width="14" height="14" class="inline-block size-3.5" /> }.into_any(),
        No => view! { <span aria-label="No" class="inline-flex"><Svg html=lucide(MINUS, "size-3.5 text-faint mx-auto") /></span> }.into_any(),
        Perm::Text(x) => view! { <span class="tag-neutral font-medium leading-[1.3] whitespace-normal">{x.clone()}</span> }.into_any(),
    };
    let sso = d["sso"].clone();
    let sso_on = sso.is_object();
    let body = groups.iter().enumerate().map(|(gi, (g, rows))| { let head = if gi == 0 { "text-left pt-1 pb-2 font-semibold text-faint" } else { "text-left pt-6 pb-2 font-semibold text-faint" }; view! {
        <tbody>
            <tr><th colspan="6" scope="colgroup" class=head>{*g}</th></tr>
            {rows.iter().map(|(label, cells)| view! {
                <tr class="border-t border-line">
                    <th scope="row" class="text-left font-normal py-3.5 pr-3">{*label}</th>
                    {cells.iter().map(|c| view! { <td class="text-center py-3.5 px-1">{cell(c)}</td> }).collect_view()}
                </tr>
            }).collect_view()}
        </tbody>
    } }).collect_view();
    let role_heads = roles.iter().map(|(name, sub)| view! {
        <th scope="col" class="text-center font-normal pt-2 pb-3">
            <span class="block font-medium text-fg">{*name}</span>
            <span class="block text-muted">{sub.clone()}</span>
        </th>
    }).collect_view();
    view! {
        {header("Roles & permissions", "What each role can see and do. Change someone’s role in People; invite client-portal users in People → Clients.".into_any(),
            Some(view! { {owner_only()} <A href="/team" attr:class="btn-primary btn-sm px-4">"Manage people"</A> }.into_any()))}
        {Sec::new("Permissions").desc(format!("{} roles · {total} {}", roles.len(), if total == 1 { "person" } else { "people" })).body("py-2 overflow-x-auto").render(view! {
            <table class="w-full min-w-[640px] table-fixed text-xs leading-[1.5]">
                <colgroup><col /><col class="w-24" /><col class="w-24" /><col class="w-24" /><col class="w-24" /><col class="w-24" /></colgroup>
                <thead>
                    <tr class="align-top">
                        <th scope="col" class="text-left font-semibold text-faint pt-2 pb-3">"Permission"</th>
                        {role_heads}
                    </tr>
                </thead>
                {body}
            </table>
            <p class="text-xs leading-[1.5] text-muted pt-4">"The assistant and MCP tools can only do what the person’s role already allows."</p>
        })}
        {Sec::new("SSO group mapping")
            .meta(view! { <span class=if sso_on { "tag-done font-medium leading-[1.3]" } else { "tag-new font-medium leading-[1.3]" }>{if sso_on { "Connected" } else { "Not connected" }}</span> })
            .desc("Your identity provider signs people in; each person’s Omnexiar role is set in People.")
            .render(view! {
                <p class="text-sm leading-[1.5] text-muted">{if sso_on {
                    format!("{} signs people in. Group-to-role mapping and SCIM provisioning are coming next.", s(&sso, "name"))
                } else { "Connect an identity provider (Okta, Entra ID) to sign people in with SSO. Group-to-role mapping comes with it.".into() }}</p>
            })}
    }.into_any()
}

// ───────────── Approval rules ─────────────

const OVERTIME: [(&str, &str, &str, Option<&str>); 5] = [
    ("daily", "Daily overtime after 8 h", "Paid at this multiple of the hourly rate", Some("daily")),
    ("weekly", "Weekly overtime after 40 h", "Paid at this multiple of the hourly rate", Some("weekly")),
    ("weekend", "Weekend work", "Paid at this multiple · needs pre-approval", Some("weekend")),
    ("flagLongTimers", "Flag timers over 10 h", "Ask the person to confirm stop time", None),
    ("fixedPrice", "Allow overtime on fixed-price projects", "Off: overtime there is unpaid by the client", None),
];

pub(crate) fn js_num(n: f64) -> String { if n.fract() == 0.0 { format!("{}", n as i64) } else { format!("{n}") } }

fn valid_multiple(t: &str) -> Option<f64> {
    let v = t.replace(',', ".").trim().parse::<f64>().ok()?;
    (!t.trim().is_empty() && v.is_finite() && (1.0..=5.0).contains(&v)).then_some(v)
}

/// Figma "Multiplier field": 72×35 pill, number + "×". 1–5 with two decimals; invalid input isn't saved.
fn multiple_field(value: f64, label: &'static str, on_change: Callback<f64>) -> AnyView {
    let text = RwSignal::new(js_num(value));
    let bad = Signal::derive(move || text.with(|t| valid_multiple(t).is_none()));
    let err_id = format!("mult-{}", label.chars().map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect::<String>());
    let err_id2 = err_id.clone();
    view! {
        <div class="shrink-0 flex flex-col items-end gap-1">
            <label class=move || format!("flex items-center justify-center rounded-full border bg-surface-2 focus-within:border-2 focus-within:border-focus w-[72px] h-control px-3 gap-0.5 {}", if bad.get() { "border-delayed" } else { "border-line" })>
                <input type="text" inputmode="decimal" prop:value=move || text.get() aria-label=format!("{label}: pay multiple") aria-invalid=move || bad.get().then_some("true")
                    aria-describedby=move || bad.get().then(|| err_id.clone())
                    on:input=move |e| {
                        let t: String = event_target_value(&e).chars().take(4).collect();
                        text.set(t.clone());
                        if let Some(v) = valid_multiple(&t) { on_change.run((v * 100.0).round() / 100.0); }
                    }
                    class="bg-transparent text-fg outline-none w-8 text-right text-sm font-semibold" />
                <span class="text-muted text-sm" aria-hidden="true">"×"</span>
            </label>
            {move || bad.get().then(|| view! { <span id=err_id2.clone() role="alert" class="text-xs leading-[1.3] text-delayed">"Enter 1–5"</span> })}
        </div>
    }.into_any()
}

#[allow(clippy::too_many_arguments)]
fn step(n: u8, last: bool, icon_html: String, title: impl IntoView + 'static, tag: &'static str, tag_class: &'static str, children: impl IntoView + 'static) -> AnyView {
    view! {
        <li class="flex gap-4">
            <div class="flex flex-col items-center gap-2 pt-3.5">
                <span class="size-8 shrink-0 grid place-items-center rounded-full bg-brand-subtle text-xs font-medium text-brand-text">{n}</span>
                {(!last).then(|| view! { <span class="w-px flex-1 bg-line-strong" aria-hidden="true"></span> })}
            </div>
            <div class="flex-1 min-w-0 py-3.5 flex flex-col gap-2">
                <div class="flex items-center gap-2">
                    <Svg html=icon_html />
                    <h3 class="flex-1 text-sm leading-[1.5] font-semibold">{title}</h3>
                    <span class=format!("tag font-medium leading-[1.3] {tag_class}")>{tag}</span>
                </div>
                <div class="flex flex-col gap-2 text-xs leading-[1.5] text-muted">{children}</div>
            </div>
        </li>
    }.into_any()
}

#[component]
pub fn Approvals() -> impl IntoView { load("/api/settings/approvals", approvals_page) }

fn approvals_page(d: Value, _data: Data) -> AnyView {
    let base = RwSignal::new(d["rules"].clone());
    let rules = RwSignal::new(d["rules"].clone());
    let reset = RwSignal::new(0u32);
    let pending = RwSignal::new(false);
    let dirty = Signal::derive(move || rules.with(|r| base.with(|b0| r != b0)));
    let save = Callback::new(move |_| {
        pending.set(true);
        let body = rules.get_untracked();
        spawn_local(async move {
            if act("/api/settings/approvals", &body, Some("Approval rules saved")).await.is_some() { base.set(rules.get_untracked()); crate::settings::refresh_nav(); }
            pending.set(false);
        });
    });
    let discard = Callback::new(move |_| { rules.set(base.get_untracked()); reset.update(|n| *n += 1); });
    let manager_lines: Vec<String> = arr(&d, "managerLines").iter().filter_map(|x| x.as_str().map(String::from)).collect();
    let unassigned: Vec<String> = arr(&d, "unassigned").iter().filter_map(|x| x.as_str().map(String::from)).collect();
    let (period, pay_date) = (s(&d, "period"), s(&d, "payDate"));
    let manager = Signal::derive(move || rules.with(|r| r["approver"] == "MANAGER"));
    let p2 = period.clone();
    let overtime = move || {
        reset.track();
        OVERTIME.iter().map(|&(key, title, sub, multiple)| view! {
            <div class=LIST_ROW>
                <div class="flex-1 min-w-0 leading-[1.5]"><p class="text-sm">{title}</p><p class="text-xs text-muted">{sub}</p></div>
                {multiple.map(|m| multiple_field(rules.with_untracked(|r| r["multipliers"][m].as_f64().unwrap_or(1.0)), title, Callback::new(move |v: f64| rules.update(|r| r["multipliers"][m] = json!(v)))))}
                <Toggle on=Signal::derive(move || rules.with(|r| b(&r["overtime"], key))) label=title on_change=Callback::new(move |v: bool| rules.update(|r| r["overtime"][key] = json!(v))) />
            </div>
        }).collect_view()
    };
    let ml = manager_lines.clone();
    let un = unassigned.clone();
    view! {
        {unsaved_guard(dirty)}
        {header("Approval rules", "Decide who approves what, in which order. Owner only.".into_any(), Some(view! {
            {owner_only()}
            <button class="btn-primary btn-sm px-4" disabled=move || pending.get() || !dirty.get() on:click=move |_| save.run(())>"Save rules"</button>
        }.into_any()))}
        {Sec::new("Timesheet approval").list().desc(format!("Runs every 2-week pay period · {period} uses this flow")).render(view! {
            <ol class="flex flex-col">
                {step(1, false, icon(si::USERS_FILL, "size-4 shrink-0 text-brand-text"), move || if manager.get() { "Line manager" } else { "Owners" }, "Always", "tag-new", view! {
                    <p>{move || if manager.get() { "Each person’s assigned manager approves their hours. Owners can always step in." } else { "Only owners approve timesheets. Managers can still see their team’s hours." }}</p>
                    {move || manager.get().then(|| view! { <p>{if ml.is_empty() { "No managers assigned yet — set them in People.".to_string() } else { ml.join(" · ") }}</p> })}
                    <div class="grid sm:grid-cols-2 gap-3 pt-1">
                        <label class="flex flex-col gap-1">
                            <span class="text-xs font-medium">"Who approves"</span>
                            <select class="input py-0 text-xs" prop:value=move || rules.with(|r| s(r, "approver")) on:change=move |e| { let v = event_target_value(&e); rules.update(|r| r["approver"] = json!(v)); }>
                                <option value="MANAGER">"Line manager"</option>
                                <option value="ADMIN">"Owners only"</option>
                            </select>
                        </label>
                        <div class="flex flex-col gap-1">
                            <span class="text-xs font-medium">"People without a manager"</span>
                            <p class="h-control flex items-center text-sm text-fg">"Owners approve them"</p>
                        </div>
                    </div>
                    {move || (manager.get() && !un.is_empty()).then(|| view! { <p>{format!("No manager yet, so owners approve them: {}.", un.join(", "))}</p> })}
                    <p>"Nobody approves their own time, except a sole owner."</p>
                })}
                {step(2, true, icon(si::LOCK_FILL16, "size-4 shrink-0 text-brand-text"), "Payroll lock", "Automatic", "tag-progress", view! {
                    <p>"Approved hours are locked when an owner closes the pay period."</p>
                    <p>{format!("Pay day for {p2} · {pay_date}")}</p>
                })}
            </ol>
        })}
        {Sec::new("Overtime rules").list().desc("Applied when timesheets are submitted · owners set the pay multiples").render(overtime)}
        {Sec::new("Leave approvals").desc("Who signs off time off · one approval is enough").render(view! {
            <dl class="grid grid-cols-[140px_1fr] gap-x-4 gap-y-3 text-xs leading-[1.5]">
                <dt class="text-muted">"Members"</dt><dd>"Their own manager or any owner"</dd>
                <dt class="text-muted">"Managers"</dt><dd>"Any owner"</dd>
                <dt class="text-muted">"Owners"</dt><dd>"Any other owner · all owners are notified"</dd>
            </dl>
            <p class="text-xs leading-[1.5] text-muted">"The first approval decides. Everyone else who was asked is told it’s been handled, and it’s recorded in the audit log."</p>
        })}
        <p class="-mt-6 flex gap-2 text-xs leading-[1.5] text-muted">
            <Svg html=icon(si::SHIELD_CHECK_FILL, "size-3.5 shrink-0 mt-0.5 text-subtle") />
            "Every approval, rejection and rule change is recorded in the audit log with who, when and the before/after values."
        </p>
        {unsaved_bar(dirty, pending.into(), save, discard)}
    }.into_any()
}

// ───────────── Time tracking ─────────────

fn round_label(m: &str) -> &'static str { match m { "up" => "Up", "down" => "Down", "nearest" => "Nearest", _ => "Off" } }
const SEL: &str = "input py-0 w-auto min-w-[120px] text-xs";
const SEL_SM: &str = "input py-0 w-auto text-xs min-w-[96px]";

fn trow(title: &'static str, sub: Option<Signal<String>>, children: impl IntoView + 'static) -> AnyView {
    view! {
        <div class=format!("{LIST_ROW} flex-wrap gap-4")>
            <div class="flex-1 min-w-[220px] flex flex-col gap-0.5">
                <p class="text-sm leading-[1.5] font-medium">{title}</p>
                {sub.map(|x| view! { <p class="text-xs leading-[1.5] text-muted">{move || x.get()}</p> })}
            </div>
            <div class="flex flex-wrap items-center gap-3">{children}</div>
        </div>
    }.into_any()
}
fn sub(x: &'static str) -> Option<Signal<String>> { Some(Signal::derive(move || x.to_string())) }
fn nums(xs: &[f64], f: fn(f64) -> String) -> Vec<(String, String)> { xs.iter().map(|x| (js_num(*x), f(*x))).collect() }

#[component]
pub fn TimeTracking() -> impl IntoView { load("/api/settings/time-rules", time_page) }

fn time_page(d: Value, _data: Data) -> AnyView {
    let base = RwSignal::new(d["rules"].clone());
    let r = RwSignal::new(d["rules"].clone());
    let pending = RwSignal::new(false);
    let dirty = Signal::derive(move || r.with(|x| base.with(|b0| x != b0)));
    let save = Callback::new(move |_| {
        pending.set(true);
        let body = r.get_untracked();
        spawn_local(async move {
            if act("/api/settings/time-rules", &body, Some("Time tracking rules saved")).await.is_some() { base.set(r.get_untracked()); }
            pending.set(false);
        });
    });
    let discard = Callback::new(move |_| r.set(base.get_untracked()));
    let get_b = move |k: &'static str| Signal::derive(move || r.with(|x| b(x, k)));
    let set_b = move |k: &'static str| Callback::new(move |v: bool| r.update(|x| x[k] = json!(v)));
    let num_str = move |k: &'static str| r.with(|x| x[k].as_f64().map(js_num).unwrap_or_default());
    let toggle = move |k: &'static str, label: &'static str| view! { <Toggle label=label on=get_b(k) on_change=set_b(k) /> }.into_any();
    let toggle_dis = move |k: &'static str, label: &'static str, dis: Signal<bool>| view! { <Toggle label=label on=get_b(k) disabled=dis on_change=set_b(k) /> }.into_any();
    let select = move |k: &'static str, label: &'static str, class: &'static str, opts: Vec<(String, String)>, dis: Option<Signal<bool>>, text: bool| view! {
        <select aria-label=label class=class disabled=move || dis.is_some_and(|x| x.get())
            on:change=move |e| { let v = event_target_value(&e); r.update(|x| x[k] = if text { json!(v) } else { serde_json::from_str::<Value>(&v).unwrap_or(json!(v)) }); }>
            {opts.into_iter().map(|(v, l)| { let v2 = v.clone(); view! { <option value=v selected=move || if text { r.with(|x| s(x, k)) == v2 } else { num_str(k) == v2 }>{l}</option> } }).collect_view()}
        </select>
    }.into_any();
    let check = move |label: &'static str, k: Option<&'static str>, dis: Signal<bool>| view! {
        <label class=move || format!("flex items-center gap-2 text-sm leading-[1.5] {}", if dis.get() { "cursor-not-allowed" } else { "cursor-pointer" })>
            <input type="checkbox" prop:checked=move || k.map_or(true, |k| r.with(|x| b(x, k))) disabled=move || dis.get()
                on:change=move |e| if let Some(k) = k { let v = event_target_checked(&e); r.update(|x| x[k] = json!(v)); }
                class="size-4 rounded-full accent-[#1268dc] cursor-[inherit] disabled:opacity-60" />
            {label}
        </label>
    }.into_any();
    let off = Signal::derive(|| false);
    let always = Signal::derive(|| true);
    let round_off = Signal::derive(move || r.with(|x| s(x, "roundMode") == "off"));
    let not = move |k: &'static str| Signal::derive(move || r.with(|x| !b(x, k)));
    let deep_sub = Some(Signal::derive(move || format!("Block · break · long break after 4. {}", if r.with(|x| b(x, "deepWork")) { "People can pick 25, 50 or 90 minutes on Track." } else { "Deep work is off." })));
    let summary = move || r.with(|x| {
        let channels = [("remindInApp", "in-app"), ("remindEmail", "email"), ("remindPush", "push")].iter().filter(|c| b(x, c.0)).count();
        let n = |k: &str| x[k].as_f64().map(js_num).unwrap_or_default();
        let req: Vec<&str> = [Some("Project"), b(x, "requireNote").then_some("description"), b(x, "requireTags").then_some("tags")].into_iter().flatten().collect();
        vec![
            ("Required", req.join(", ")),
            ("Rounding", if s(x, "roundMode") == "off" { "Exact time".into() } else { format!("{} {} min", round_label(&s(x, "roundMode")), n("roundMin")) }),
            ("Idle", if b(x, "idleCheck") { format!("Ask after {} min", n("idleAfterMin")) } else { "Off".into() }),
            ("Deep work", if b(x, "deepWork") { format!("{} min blocks · {} min break", n("deepBlockMin"), n("deepBreakMin")) } else { "Off".into() }),
            ("Goal", format!("{} h · {}% billable", n("weeklyGoalH"), n("billableGoalPct"))),
            ("Reminder", if b(x, "remind") && channels > 0 { format!("{} · {channels} channel{}", s(x, "remindAt"), if channels == 1 { "" } else { "s" }) } else { "Off".into() }),
            ("Lock", if b(x, "lockOlder") { format!("After approval · older than {} days", n("lockOlderDays")) } else { "After approval".into() }),
        ]
    }).into_iter().map(|(k, v)| view! { <div class="flex justify-between gap-3"><dt class="text-muted">{k}</dt><dd class="text-right">{v}</dd></div> }).collect_view();
    let rem_off = not("remind");
    view! {
        {unsaved_guard(dirty)}
        {header("Time tracking", "Rules for every timer and entry: required fields, rounding, idle detection, goals, reminders and locking.".into_any(), Some(view! {
            {owner_only()}
            <button class="btn-primary btn-sm px-4" disabled=move || pending.get() || !dirty.get() on:click=move |_| save.run(())>{move || if pending.get() { "Saving…" } else { "Save rules" }}</button>
        }.into_any()))}
        <p class="-mt-4 rounded-xl bg-brand-subtle px-4 py-3 flex gap-2 text-xs leading-[1.5] text-fg">
            <Svg html=lucide(ui::lucide::SHIELD_CHECK, "size-4 shrink-0 text-brand-text") />"Rule changes apply to new entries and are written to the audit log."
        </p>
        {Sec::new("Entries").list().desc("What every time entry needs before it can be saved or submitted.").render(view! {
            {trow("Required fields", sub("Checked when an entry is added by hand; missing fields block “Submit pay period”."), view! {
                <fieldset class="flex flex-wrap items-center gap-4">
                    <legend class="sr-only">"Required fields"</legend>
                    {check("Project / task", None, always)}
                    {check("Description", Some("requireNote"), off)}
                    {check("Tags", Some("requireTags"), off)}
                </fieldset>
            })}
            {trow("New entries are billable by default", sub("Members can switch an entry to non-billable."), toggle("billableDefault", "New entries are billable by default"))}
            {trow("Flag entries longer than", sub("Usually a forgotten timer. Flagged on the timesheet and in approvals."), select("flagAfterH", "Flag entries longer than", SEL, nums(&[6.0, 8.0, 10.0, 12.0], |h| format!("{} h", js_num(h))), None, false))}
            {trow("Split timers that run past midnight", sub("Keeps each day’s total right."), toggle("splitAtMidnight", "Split timers that run past midnight"))}
        })}
        {Sec::new("Rounding").list().desc("Applied to time typed in by hand. Timers always keep the exact tracked time.").render(view! {
            {trow("Round time", None, view! {
                <div class="seg" role="radiogroup" aria-label="Round time">
                    {["off", "up", "down", "nearest"].into_iter().map(|m| view! {
                        <button type="button" role="radio" aria-checked=move || r.with(|x| s(x, "roundMode") == m).to_string() on:click=move |_| r.update(|x| x["roundMode"] = json!(m))
                            class=move || format!("seg-item px-3 {}", if r.with(|x| s(x, "roundMode") == m) { "seg-on" } else { "" })>{round_label(m)}</button>
                    }).collect_view()}
                </div>
                {select("roundMin", "Round to", SEL, nums(&[5.0, 6.0, 10.0, 15.0], |m| format!("{} minutes", js_num(m))), Some(round_off), false)}
            })}
            {trow("Round each entry, not the day total", sub("Matches how most clients expect invoices to add up."), toggle_dis("roundEach", "Round each entry, not the day total", round_off))}
        })}
        {Sec::new("Idle check & deep work").list().render(view! {
            {trow("Ask when someone is idle with a timer running", sub("The web and desktop apps watch for no keyboard or mouse activity. Nothing is recorded until they choose."), toggle("idleCheck", "Ask when someone is idle"))}
            {trow("Idle after", sub("Default for everyone. People can pick their own time on each device."), select("idleAfterMin", "Idle after", SEL, nums(&[5.0, 10.0, 15.0, 30.0, 60.0], |m| if m == 60.0 { "1 hour".into() } else { format!("{} minutes", js_num(m)) }), Some(not("idleCheck")), false))}
            {trow("Deep work blocks", deep_sub, view! {
                {select("deepBlockMin", "Deep work block length", SEL_SM, nums(&[25.0, 50.0, 90.0], |m| format!("{} min", js_num(m))), Some(not("deepWork")), false)}
                {select("deepBreakMin", "Break length", SEL_SM, nums(&[5.0, 10.0], |m| format!("{} min", js_num(m))), Some(not("deepWork")), false)}
                {select("deepLongBreakMin", "Long break length", SEL_SM, nums(&[15.0, 20.0, 30.0], |m| format!("{} min", js_num(m))), Some(not("deepWork")), false)}
                {toggle("deepWork", "Allow deep work blocks")}
            })}
        })}
        {Sec::new("Goals & reminders").list().desc("Goals follow each person’s working hours and approved time off.").render(view! {
            {trow("Weekly goal", sub("Per person. Track shows a fifth of it as the daily goal."), select("weeklyGoalH", "Weekly goal", SEL, nums(&[20.0, 30.0, 35.0, 37.5, 40.0], |h| format!("{} h", js_num(h))), None, false))}
            {trow("Billable share goal", sub("Share of logged time that should be billable. Shown on Track and in Reports."), select("billableGoalPct", "Billable share goal", SEL, nums(&[50.0, 60.0, 70.0, 75.0, 80.0, 90.0], |p| format!("{}%", js_num(p))), None, false))}
            {trow("Remind people below their daily goal", sub("Workdays, in the company timezone. Nobody on approved time off is reminded."), toggle("remind", "Remind people below their daily goal"))}
            {trow("When and how", None, view! {
                {select("remindAt", "Reminder time", SEL_SM, ["15:00", "16:00", "17:00", "18:00"].iter().map(|t| (t.to_string(), t.to_string())).collect(), Some(rem_off), true)}
                <fieldset class="flex flex-wrap items-center gap-4" disabled=move || rem_off.get()>
                    <legend class="sr-only">"Reminder channels"</legend>
                    {check("In-app", Some("remindInApp"), rem_off)}
                    {check("Email", Some("remindEmail"), rem_off)}
                    {check("Push", Some("remindPush"), rem_off)}
                </fieldset>
            })}
            {trow("Tell managers about missing timesheets", sub("Two days before the pay period closes."), toggle("tellManagers", "Tell managers about missing timesheets"))}
        })}
        {Sec::new("Locking").list().render(view! {
            {trow("Lock entries once the pay period is submitted or approved", sub("Always on — approved time feeds payroll and invoices."), view! { <Toggle label="Lock entries once approved" on=true disabled=true on_change=Callback::new(|_| {}) /> })}
            {trow("Also lock entries older than", sub("Stops back-dated edits before approval. Owners are never blocked."), view! {
                {select("lockOlderDays", "Lock entries older than", SEL, nums(&[7.0, 14.0, 30.0], |n| format!("{} days", js_num(n))), Some(not("lockOlder")), false)}
                {toggle("lockOlder", "Also lock older entries")}
            })}
            {trow("Owners can reopen approved time", sub("Managers reopen their team’s weeks; owners also their own. Every change goes to the audit log."), view! { <Toggle label="Owners can reopen approved time" on=true disabled=true on_change=Callback::new(|_| {}) /> })}
        })}
        {Sec::new("What members see").render(view! { <dl class="flex flex-col gap-2.5 text-xs leading-[1.5]">{summary}</dl> })}
        {unsaved_bar(dirty, pending.into(), save, discard)}
    }.into_any()
}

// ───────────── Setup guide ─────────────

#[component]
pub fn Setup() -> impl IntoView { load("/api/settings/setup", setup_page) }

fn setup_page(d: Value, _data: Data) -> AnyView {
    let steps = arr(&d, "steps");
    let done = d["done"].as_i64().unwrap_or(0);
    let total = d["total"].as_i64().unwrap_or(1).max(1);
    let pct = ((done as f64 / total as f64) * 100.0).round();
    let word = match total { 6 => "Six".to_string(), 7 => "Seven".into(), 8 => "Eight".into(), 9 => "Nine".into(), 10 => "Ten".into(), n => n.to_string() };
    let optional = steps.iter().any(|x| b(x, "optional"));
    let sub = format!("{word} steps to get Omnexiar ready for your company{}. You can come back to any step later.", if optional { ", plus optional ones" } else { "" });
    let rows = steps.iter().enumerate().map(|(i, st)| {
        let done = b(st, "done");
        let optional = b(st, "optional");
        let href = s(st, "href");
        let cta = s(st, "cta");
        view! {
            <li class=format!("{LIST_ROW} gap-3.5")>
                <span class=format!("size-7 shrink-0 grid place-items-center rounded-full text-xs font-medium {}", if done { "bg-delivered-bg text-delivered" } else { "bg-surface-2 text-muted" })>
                    {if done { view! { <img src="/brand/icons/check-circle-fill.svg" alt="Done" width="16" height="16" class="size-4" /> }.into_any() } else { (i + 1).to_string().into_any() }}
                </span>
                <div class="flex-1 min-w-0 flex flex-col gap-0.5 leading-[1.5]">
                    <p class=format!("text-sm font-semibold max-md:text-[15px] {}", if done { "text-muted max-md:text-fg" } else { "text-fg" })>{s(st, "title")}{optional.then(|| view! { <span class="ml-2 tag-neutral text-xs font-medium">"Optional · not counted"</span> })}</p>
                    <p class="text-xs text-muted md:truncate max-md:text-[13px]">{s(st, "detail")}</p>
                </div>
                {if b(st, "soon") {
                    view! { <span class="tag-new font-medium leading-[1.3]">"Coming soon"</span> }.into_any()
                } else if done {
                    view! { <A href=href attr:class="text-xs leading-[1.3] font-medium text-brand-text hover:underline min-h-11 grid place-items-center px-2">"Edit"</A> }.into_any()
                } else {
                    view! { <A href=href attr:class=format!("{} btn-sm px-4", if optional { "btn-secondary" } else { "btn-primary" })>{cta}</A> }.into_any()
                }}
            </li>
        }
    }).collect_view();
    view! {
        {header("Set up your workspace", sub.into_any(), None)}
        {Sec::new(view! { <span class="sr-only">"Steps"</span> }).list().meta(view! {
            <span class="flex flex-1 min-w-[240px] items-center gap-2.5">
                <span class="text-base leading-[1.4] font-semibold whitespace-nowrap">{format!("{done} of {total} done")}</span>
                <span class="flex-1 h-2 rounded bg-track overflow-hidden" role="progressbar" aria-valuemin="0" aria-valuemax=total.to_string() aria-valuenow=done.to_string() aria-label="Setup progress">
                    <span class="block h-full rounded bg-brand" style=format!("width:{pct}%")></span>
                </span>
            </span>
        }).render(view! { <ol class="flex flex-col">{rows}</ol> })}
        <crate::pages_import::ImportData />
    }.into_any()
}

// ───────────── Audit log ─────────────

const TABS: [(&str, &str); 8] = [("all", "All"), ("security", "Security"), ("money", "Money"), ("contracts", "Contracts"), ("people", "People"), ("approvals", "Approvals"), ("settings", "Settings"), ("ai", "AI & API")];
const RANGES: [(&str, &str); 3] = [("7", "Last 7 days"), ("30", "30 days"), ("custom", "Custom")];
fn cat(c: &str) -> (&'static str, &'static str) {
    match c {
        "SECURITY" => ("Security", "tag-done"), "MONEY" => ("Money", "tag-warning"), "CONTRACTS" => ("Contracts", "tag-new"), "PEOPLE" => ("People", "tag-new"),
        "APPROVALS" => ("Approvals", "tag-new"), "SETTINGS" => ("Settings", "tag-progress"), "AI" => ("AI & API", "tag-progress"), _ => ("", "tag-new"),
    }
}

#[derive(Clone, Default, PartialEq)]
struct Filters { q: String, tab: String, range: String, from: String, to: String }
impl Filters {
    fn href(&self, base: &str) -> String {
        let enc = |x: &str| String::from(js_sys::encode_uri_component(x));
        let mut p = vec![];
        if !self.q.is_empty() { p.push(format!("q={}", enc(&self.q))); }
        if self.tab != "all" { p.push(format!("cat={}", self.tab)); }
        if self.range != "7" { p.push(format!("range={}", self.range)); }
        if self.range == "custom" {
            if !self.from.is_empty() { p.push(format!("from={}", self.from)); }
            if !self.to.is_empty() { p.push(format!("to={}", self.to)); }
        }
        if p.is_empty() { base.to_string() } else { format!("{base}?{}", p.join("&")) }
    }
    fn patch(&self, f: impl FnOnce(&mut Filters)) -> Filters { let mut n = self.clone(); f(&mut n); n }
}

#[component]
pub fn Audit() -> impl IntoView {
    let query = use_query_map();
    let filters = Memo::new(move |_| query.with(|m| {
        let get = |k: &str| m.get(k).unwrap_or_default();
        let tab = get("cat");
        let range = get("range");
        let iso = |x: String| if x.len() == 10 && x.chars().filter(|c| *c == '-').count() == 2 { x } else { String::new() };
        Filters {
            q: get("q").trim().chars().take(80).collect(),
            tab: if TABS.iter().any(|t| t.0 == tab) { tab } else { "all".into() },
            range: if RANGES.iter().any(|r| r.0 == range) { range } else { "7".into() },
            from: iso(get("from")), to: iso(get("to")),
        }
    }));
    let data: Data = LocalResource::new(move || { let path = filters.get().href("/api/settings/audit"); async move { api::get::<Value>(&path).await } });
    view! {
        // While loading: a placeholder in the shape of what comes.
        {move || data.get().is_none().then(|| view! { <div class="card p-6 flex flex-col gap-6"><crate::ui::SkelText lines=3 /><crate::ui::SkelText lines=4 /></div> })}
        {move || data.get().map(|r| match r {
            Ok(d) => audit_page(d, filters.get_untracked()),
            Err(e) => load_error(e),
        })}
    }
}

fn audit_page(d: Value, f: Filters) -> AnyView {
    let navigate = use_navigate();
    let events = arr(&d, "events");
    let more = b(&d, "more");
    let broken = b(&d, "broken");
    let q = RwSignal::new(f.q.clone());
    let from = RwSignal::new(f.from.clone());
    let to = RwSignal::new(f.to.clone());
    let f_search = f.clone();
    let nav2 = navigate.clone();
    let search = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        let next = f_search.patch(|n| n.q = q.get_untracked().trim().chars().take(80).collect());
        nav2(&next.href("/settings/audit"), Default::default());
    };
    let f_custom = f.clone();
    let apply = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        let next = f_custom.patch(|n| { n.range = "custom".into(); n.from = from.get_untracked(); n.to = to.get_untracked(); });
        navigate(&next.href("/settings/audit"), Default::default());
    };
    let seg_item = |active: bool| format!("seg-item px-3.5 {}", if active { "seg-on" } else { "" });
    let tabs = TABS.iter().map(|&(k, l)| { let h = f.patch(|n| n.tab = k.into()).href("/settings/audit"); view! { <A href=h attr:aria-current=(f.tab == k).then_some("page") attr:class=seg_item(f.tab == k)>{l}</A> } }).collect_view();
    let ranges = RANGES.iter().map(|&(k, l)| { let h = f.patch(|n| n.range = k.into()).href("/settings/audit"); view! { <A href=h attr:aria-current=(f.range == k).then_some("page") attr:class=seg_item(f.range == k)>{l}</A> } }).collect_view();
    let rows = events.iter().map(|r| {
        let alert = b(r, "alert");
        let (label, cls) = cat(&s(r, "category"));
        let label = if label.is_empty() { s(r, "category") } else { label.to_string() };
        let actor = r["actorName"].as_str().map(String::from);
        view! {
            <tr class="border-t border-line">
                <td class="py-3.5 pl-5 pr-3 text-muted"><time datetime=s(r, "at")>{s(r, "when")}</time></td>
                <td class="py-3.5 px-3">
                    {match actor {
                        Some(n) => view! { <span class="flex items-center gap-2 min-w-0"><Avatar name=n.clone() size=24 /><span class="truncate">{n.clone()}</span></span> }.into_any(),
                        None => view! { <span class=if alert { "text-delayed" } else { "text-muted" }>"Unknown"</span> }.into_any(),
                    }}
                </td>
                <td class="py-3.5 px-3 break-words">{s(r, "what")}</td>
                <td class="py-3.5 px-3"><span class=format!("font-medium leading-[1.3] {}", if alert { "tag-delayed" } else { cls })>{label}</span></td>
                <td class="py-3.5 pl-3 pr-5 text-muted break-words">{s(r, "ipDevice")}</td>
            </tr>
        }
    }).collect_view();
    let custom = f.range == "custom";
    view! {
        {header("Audit log", "Every sign-in, permission change, approval, rate change, invoice, settings change and export. Append-only and tamper-evident.".into_any(), Some(view! {
            {owner_only()}
            <a href=f.href("/api/audit/export") class="btn-secondary btn-sm px-4" rel="external">"Export CSV"</a>
        }.into_any()))}
        <div class="flex flex-col gap-4">
            <div class="flex flex-wrap gap-3 items-center">
                <form on:submit=search class="relative flex-1 min-w-[150px]" role="search">
                    <input type="search" name="q" prop:value=move || q.get() on:input=move |e| q.set(event_target_value(&e)) maxlength="80" placeholder="Search by person, action or item" aria-label="Search the audit log" class="input" />
                </form>
                <nav class="seg" aria-label="Category">{tabs}</nav>
                <nav class="seg" aria-label="Date range">{ranges}</nav>
            </div>
            {custom.then(|| view! {
                <form on:submit=apply class="flex flex-wrap items-end gap-3">
                    <label class="flex flex-col gap-1 text-xs font-medium text-muted">"From"<input type="date" name="from" prop:value=move || from.get() on:input=move |e| from.set(event_target_value(&e)) class="input " /></label>
                    <label class="flex flex-col gap-1 text-xs font-medium text-muted">"To"<input type="date" name="to" prop:value=move || to.get() on:input=move |e| to.set(event_target_value(&e)) class="input " /></label>
                    <button class="btn-secondary ">"Apply"</button>
                </form>
            })}
            <div class="rounded-xl bg-surface overflow-x-auto">
                <table class="w-full min-w-[720px] table-fixed text-xs leading-[1.5]">
                    <colgroup><col class="w-[124px]" /><col class="w-[156px]" /><col /><col class="w-[108px]" /><col class="w-[148px]" /></colgroup>
                    <thead>
                        <tr class="text-left text-xs leading-[1.3] font-semibold text-faint">
                            <th scope="col" class="py-3.5 pl-5 pr-3">"When"</th>
                            <th scope="col" class="py-3.5 px-3">"Who"</th>
                            <th scope="col" class="py-3.5 px-3">"What"</th>
                            <th scope="col" class="py-3.5 px-3">"Category"</th>
                            <th scope="col" class="py-3.5 pl-3 pr-5">"IP / device"</th>
                        </tr>
                    </thead>
                    <tbody>
                        {rows}
                        {events.is_empty().then(|| view! { <tr><td colspan="5" class="py-10 text-center text-muted">"No events match these filters."</td></tr> })}
                    </tbody>
                </table>
                {more.then(|| view! { <p class="border-t border-line px-5 py-3.5 text-xs text-muted">"Showing the latest 200. Narrow the filters or export CSV for everything."</p> })}
            </div>
            <p class=format!("flex gap-2 text-xs leading-[1.5] pt-1 {}", if broken { "text-delayed" } else { "text-muted" }) role=broken.then_some("alert")>
                {if broken {
                    view! { <Svg html=lucide(SHIELD_ALERT, "size-3.5 shrink-0 mt-0.5") /> }.into_any()
                } else {
                    view! { <Svg html=icon(si::SHIELD_CHECK_FILL, "size-3.5 shrink-0 mt-0.5 text-delivered") /> }.into_any()
                }}
                {if broken { "Chain broken: an event was edited or deleted outside the app. Export the log and investigate." } else { "Chain intact · each event stores a hash of the previous one, so edited or deleted rows are detected." }}
            </p>
        </div>
    }.into_any()
}
