//! Settings → money pages (owner only): Invoicing & VAT (InvoicingSettingsClient.tsx + BrandingDefaults.tsx), Trading
//! names (TradingNamesClient.tsx) and Wise payments (WiseSettingsClient.tsx, WiseMatchingCard.tsx, TransferHookRow.tsx).
//! Desktop layouts. Nothing here calls Wise or DNS: those buttons say they aren't connected in this version.
use crate::contracts::branding::BrandingDefaults;
use crate::finance_math as fm;
use crate::projects::Modal;
use crate::settings::{act, arr, b, header, load_error, owner_only, s, unsaved_bar, unsaved_guard, Sec, Toggle, LIST_ROW};
use crate::settings_icons::{self as si, icon};
use crate::settings_ws::{ask_view, copy_text, Ask, Data};
use crate::ui::{self, lucide, Svg};
use crate::api;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use serde_json::{json, Value};

const LEGAL_NAME: &str = "ROMBI PIXEL LTD";
const LEGAL_NUMBER: &str = "15947340";
const LEGAL_ADDRESS: &str = "Suite A, 82 James Carter Road, Bury St. Edmunds, IP28 7DE";
const PLUS: &str = r#"<path d="M5 12h14"/><path d="M12 5v14"/>"#;
const CHECK_CIRCLE_2: &str = r#"<circle cx="12" cy="12" r="10"/><path d="m9 12 2 2 4-4"/>"#;

fn slug(x: &str) -> String {
    let v: String = x.to_lowercase().chars().filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit()).take(24).collect();
    if v.is_empty() { "field".into() } else { v }
}
fn unique_id(name: &str, taken: &[Value]) -> String {
    let base = slug(name);
    let mut id = base.clone();
    let mut i = 2;
    while taken.iter().any(|x| s(x, "id") == id) { id = format!("{base}{i}"); i += 1; }
    id
}
fn has_counter(f: &str) -> bool {
    let mut rest = f;
    while let Some(i) = rest.find("{#") {
        let after = &rest[i + 1..];
        let hashes = after.chars().take_while(|c| *c == '#').count();
        if after[hashes..].starts_with('}') { return true; }
        rest = &rest[i + 1..];
    }
    false
}

// ───────────── Invoicing & VAT ─────────────

const FIELD_TYPES: [(&str, &str); 8] = [("text", "Text"), ("number", "Number"), ("date", "Date"), ("dropdown", "Dropdown"), ("person", "Person"), ("email", "Email"), ("currency", "Currency"), ("daterange", "Date range")];
fn type_label(t: &str) -> &'static str { FIELD_TYPES.iter().find(|x| x.0 == t).map(|x| x.1).unwrap_or("Text") }
fn blank_field() -> Value { json!({ "id": "", "name": "", "type": "text", "options": [], "clients": "all", "required": false, "onPdf": true, "clientCanFill": false }) }

#[component]
pub fn Invoicing() -> impl IntoView {
    let data: Data = LocalResource::new(|| api::get::<Value>("/api/settings/invoicing"));
    view! {
        {move || data.get().map(|r| match r {
            Ok(d) => invoicing_page(d),
            Err(e) => load_error(e),
        })}
        <BrandingDefaults />
    }
}

fn invoicing_page(d: Value) -> AnyView {
    let base = RwSignal::new(d["settings"].clone());
    let st = RwSignal::new(d["settings"].clone());
    let pending = RwSignal::new(false);
    let dirty = Signal::derive(move || st.with(|x| base.with(|b0| x != b0)));
    let clients = StoredValue::new(arr(&d, "clients"));
    let next_counter = d["nextCounter"].as_u64().unwrap_or(1);
    let year = d["year"].as_i64().unwrap_or(2026) as i32;
    let rate_dlg = RwSignal::new(None::<Value>); // {"new": true} or the rate
    let field_dlg = RwSignal::new(false);
    let draft = RwSignal::new(blank_field());
    let editing = RwSignal::new(None::<String>);

    let save = Callback::new(move |_| {
        pending.set(true);
        let body = st.get_untracked();
        spawn_local(async move {
            if act("/api/settings/invoicing", &body, None).await.is_some() { base.set(st.get_untracked()); crate::settings::refresh_nav(); }
            pending.set(false);
        });
    });
    let discard = Callback::new(move |_| st.set(base.get_untracked()));
    let client_label = move |f: &Value| -> String {
        match f["clients"].as_array() {
            None => "All clients".into(),
            Some(ids) => {
                let names: Vec<String> = clients.with_value(|cs| ids.iter().filter_map(|id| cs.iter().find(|c| c["id"] == *id).map(|c| s(c, "name"))).collect());
                if names.is_empty() { "No clients".into() } else { names.join(", ") }
            }
        }
    };
    let close_field = move || { field_dlg.set(false); draft.set(blank_field()); editing.set(None); };
    let submit_field = move || {
        let d0 = draft.get_untracked();
        let name = s(&d0, "name").trim().to_string();
        if name.is_empty() { crate::settings::tt().error("Give the field a name"); return; }
        let was = editing.get_untracked();
        st.update(|x| {
            let fields = x["customFields"].as_array_mut().expect("fields");
            let mut f = d0.clone();
            f["name"] = json!(name);
            match &was {
                Some(id) => { for g in fields.iter_mut() { if s(g, "id") == *id { *g = f.clone(); } } }
                None => { f["id"] = json!(unique_id(&name, fields)); fields.push(f); }
            }
        });
        crate::settings::tt().success(format!("{name} {} — save changes to apply it", if was.is_some() { "updated" } else { "added" }));
        close_field();
    };
    let remove_field = move |id: String| {
        let (idx, gone) = st.with_untracked(|x| { let fs = arr(x, "customFields"); let i = fs.iter().position(|f| s(f, "id") == id).unwrap_or(0); (i, fs.get(i).cloned().unwrap_or(Value::Null)) });
        st.update(|x| if let Some(a) = x["customFields"].as_array_mut() { a.retain(|f| s(f, "id") != id); });
        close_field();
        let g2 = gone.clone();
        crate::settings::tt().action(format!("Removed {}", s(&gone, "name")), "Undo", true, move || st.update(|x| if let Some(a) = x["customFields"].as_array_mut() { let i = idx.min(a.len()); a.insert(i, g2.clone()); }));
    };
    let up_rates = move |f: &dyn Fn(&mut Vec<Value>)| st.update(|x| if let Some(a) = x["vatRates"].as_array_mut() { f(a) });
    let up_rates = StoredValue::new_local(up_rates);
    let set_default = move |id: String| st.update(|x| if let Some(a) = x["vatRates"].as_array_mut() { for r in a.iter_mut() { let me = s(r, "id") == id; r["isDefault"] = json!(me); if me { r["on"] = json!(true); } } });
    let set_on = move |id: String, v: bool| st.update(|x| if let Some(a) = x["vatRates"].as_array_mut() { for r in a.iter_mut() { if s(r, "id") == id { r["on"] = json!(v); } } });
    let _ = up_rates;
    let save_rate = move |r: Value| {
        let dlg = rate_dlg.get_untracked().unwrap_or(Value::Null);
        st.update(|x| {
            let Some(a) = x["vatRates"].as_array_mut() else { return };
            if b(&dlg, "new") {
                let id = unique_id(&s(&r, "name"), a);
                let mut n = r.clone();
                n["id"] = json!(id);
                n["isDefault"] = json!(false);
                a.push(n);
            } else {
                let target = s(&dlg, "id");
                for x in a.iter_mut() {
                    if s(x, "id") == target {
                        let was_default = b(x, "isDefault");
                        let mut n = r.clone();
                        n["id"] = json!(target.clone());
                        n["isDefault"] = json!(was_default || b(&r, "isDefault"));
                        *x = n;
                    } else if b(&r, "isDefault") { x["isDefault"] = json!(false); }
                }
            }
        });
        rate_dlg.set(None);
    };
    let preview = move || st.with(|x| { let f = s(x, "numberFormat"); if has_counter(&f) { fm::format_number(&f, year, next_counter) } else { "add a {###} counter".into() } });

    let rates = move || st.with(|x| arr(x, "vatRates")).into_iter().map(|r| {
        let (id, name) = (s(&r, "id"), s(&r, "name"));
        let pct = r["pct"].as_f64().map(fm::fmt_pct).unwrap_or_else(|| "—".into());
        let is_default = b(&r, "isDefault");
        let (id1, id2) = (id.clone(), id.clone());
        let r2 = r.clone();
        view! {
            <tr class="border-b border-line last:border-0">
                <td class="py-1.5"><button type="button" class="min-h-11 text-left text-sm leading-[1.5] hover:underline" on:click=move |_| rate_dlg.set(Some(r2.clone()))>{name.clone()}</button></td>
                <td class="py-1.5 font-medium">{pct}</td>
                <td class="py-1.5 text-muted">{s(&r, "appliesTo")}</td>
                <td class="py-1.5 text-center">
                    <label class="inline-grid place-items-center size-11 cursor-pointer">
                        <input type="radio" name="vat-default" class="size-4 accent-[#1268dc]" prop:checked=is_default aria-label=format!("Default: {name}") on:change=move |_| set_default(id1.clone()) />
                    </label>
                </td>
                <td class="py-1.5 text-center"><span class="inline-grid place-items-center"><Toggle on=b(&r, "on") disabled=is_default label=format!("{name} on") on_change=Callback::new(move |v| set_on(id2.clone(), v)) /></span></td>
            </tr>
        }
    }).collect_view();

    let fields = move || {
        let fs = st.with(|x| arr(x, "customFields"));
        let empty = fs.is_empty();
        view! {
            {empty.then(|| view! { <p class="py-3.5 text-xs leading-[1.5] text-muted">"No custom fields yet."</p> })}
            <ul class="flex flex-col">
                {fs.into_iter().map(|f| {
                    let name = s(&f, "name");
                    let ty = s(&f, "type");
                    let meta = format!("{}{} · {}", type_label(&ty), if ty == "dropdown" { format!(" · {} options", arr(&f, "options").len()) } else { String::new() }, client_label(&f));
                    let f2 = f.clone();
                    view! {
                        <li class=LIST_ROW>
                            <Svg html=lucide(ui::lucide::HASH, "size-4 text-muted shrink-0") />
                            <div class="flex-1 min-w-0"><p class="text-sm leading-[1.5] font-semibold">{name.clone()}</p><p class="text-xs leading-[1.5] text-muted">{meta}</p></div>
                            {b(&f, "required").then(|| view! { <span class="tag-warning font-medium">"Required"</span> })}
                            <span class="tag-new font-medium">{if b(&f, "onPdf") { "On PDF" } else { "Internal only" }}</span>
                            <button type="button" aria-label=format!("Edit {name}") class="size-11 -my-2 -mr-3 grid place-items-center rounded-full text-muted hover:bg-hover hover:text-fg"
                                on:click=move |_| { editing.set(Some(s(&f2, "id"))); draft.set(f2.clone()); field_dlg.set(true); }><Svg html=lucide(ui::lucide::PENCIL, "size-4") /></button>
                        </li>
                    }
                }).collect_view()}
            </ul>
        }
    };

    let text_input = move |id: &'static str, key: &'static str, max: &'static str| view! {
        <input id=id class="input" maxlength=max prop:value=move || st.with(|x| s(x, key)) on:input=move |e| { let v = event_target_value(&e); st.update(|x| x[key] = json!(v)); } />
    };

    view! {
        {unsaved_guard(dirty)}
        {header("Invoicing & VAT", "Tax, VAT rates, custom fields and numbering for every invoice. Owner only.".into_any(), Some(view! {
            {owner_only()}
            <button type="button" class="btn-primary btn-sm" disabled=move || !dirty.get() || pending.get() on:click=move |_| save.run(())>{move || if pending.get() { "Saving…" } else { "Save changes" }}</button>
        }.into_any()))}
        {Sec::new("VAT & tax rates").desc("Shown in the VAT picker on every invoice line").body("py-2 overflow-x-auto")
            .action(view! { <button type="button" class="btn-secondary btn-sm" on:click=move |_| rate_dlg.set(Some(json!({ "new": true })))><Svg html=lucide(PLUS, "size-3.5") />"Add tax rate"</button> })
            .render(view! {
                <table class="w-full min-w-[560px] text-xs">
                    <caption class="sr-only">"VAT and tax rates"</caption>
                    <thead><tr class="border-b border-line">
                        <th scope="col" class="th-cell text-left py-3">"Name"</th><th scope="col" class="th-cell text-left py-3 w-[80px]">"Rate"</th>
                        <th scope="col" class="th-cell text-left py-3 w-[200px]">"Applies to"</th><th scope="col" class="th-cell text-center py-3 w-[72px]">"Default"</th><th scope="col" class="th-cell text-center py-3 w-[60px]">"On"</th>
                    </tr></thead>
                    <tbody>{rates}</tbody>
                </table>
            })}
        {Sec::new("Invoice custom fields").list().desc("Extra fields clients ask for — PO numbers, cost centres, approvers")
            .action(view! { <button type="button" class="btn-secondary btn-sm" on:click=move |_| { draft.set(blank_field()); editing.set(None); field_dlg.set(true); }><Svg html=lucide(PLUS, "size-3.5") />"Add custom field"</button> })
            .render(fields)}
        {Sec::new("Numbering & defaults").render(view! {
            <div><label class="label mb-1" for="nd-format">"Number format"</label>
                {text_input("nd-format", "numberFormat", "40")}
                <p id="nd-next" class="text-xs leading-[1.5] text-muted mt-1">{move || format!("Next: {}. Tokens: {{YYYY}}, {{YY}}, {{###}}.", preview())}</p></div>
            <div><label class="label mb-1" for="nd-terms">"Default payment terms (days)"</label>
                <input id="nd-terms" class="input" inputmode="numeric" prop:value=move || st.with(|x| x["paymentTermsDays"].as_i64().unwrap_or(0).to_string())
                    on:input=move |e| { let digits: String = event_target_value(&e).chars().filter(|c| c.is_ascii_digit()).collect(); let n = digits.parse::<i64>().unwrap_or(0).min(120); st.update(|x| x["paymentTermsDays"] = json!(n)); } /></div>
            <div><label class="label mb-1" for="nd-vat">"Company VAT number"</label>{text_input("nd-vat", "companyVat", "32")}</div>
            <div><label class="label mb-1" for="nd-late">"Late fee"</label>{text_input("nd-late", "lateFee", "60")}</div>
            <div>
                <h3 class="label mb-1">"Logo, colours and legal footer"</h3>
                <p class="text-xs leading-[1.5] text-muted">"Picked automatically from each client’s trading name, the same way as emails. Clients without one get Omnexiar with ROMBI PIXEL LTD.’s details. Manage them in Settings → Trading names."</p>
                <A href="/settings/trading-names" attr:class="inline-flex items-center min-h-11 text-xs font-medium text-brand-text hover:underline">"Manage trading names →"</A>
            </div>
        })}
        {move || field_dlg.get().then(|| field_modal(draft, editing, clients.get_value(), Callback::new(move |_| close_field()), Callback::new(move |_| submit_field()), Callback::new(move |id: String| remove_field(id))))}
        {move || rate_dlg.get().map(|r| rate_modal(if b(&r, "new") { None } else { Some(r) }, Callback::new(move |_| rate_dlg.set(None)), Callback::new(save_rate)))}
        {unsaved_bar(dirty, pending.into(), save, discard)}
    }.into_any()
}

fn field_modal(draft: RwSignal<Value>, editing: RwSignal<Option<String>>, clients: Vec<Value>, close: Callback<()>, submit: Callback<()>, remove: Callback<String>) -> AnyView {
    let is_edit = editing.get_untracked().is_some();
    let toggles = [("required", "Required before sending"), ("onPdf", "Show on the PDF"), ("clientCanFill", "Client can fill it in the portal")];
    view! {
        <Modal title=if is_edit { "Edit custom field" } else { "New custom field" } size="520" close=close>
            <form class="flex flex-col gap-4" on:submit=move |e| { e.prevent_default(); submit.run(()); }>
                <div><label class="label" for="nf-name">"Field name "<span class="text-delayed">"*"</span></label>
                    <input id="nf-name" class="input" maxlength="60" autofocus placeholder="Purchase approver email" prop:value=move || draft.with(|d| s(d, "name")) on:input=move |e| { let v = event_target_value(&e); draft.update(|d| d["name"] = json!(v)); } /></div>
                <fieldset>
                    <legend class="label">"Type"</legend>
                    <div class="flex flex-wrap gap-2">
                        {FIELD_TYPES.iter().map(|&(t, l)| view! {
                            <button type="button" aria-pressed=move || draft.with(|d| s(d, "type") == t).to_string() on:click=move |_| draft.update(|d| d["type"] = json!(t))
                                class=move || format!("h-control px-3 rounded-full text-xs font-medium border {}", if draft.with(|d| s(d, "type") == t) { "bg-brand border-brand text-white" } else { "bg-surface-2 border-line text-fg hover:bg-hover" })>{l}</button>
                        }).collect_view()}
                    </div>
                </fieldset>
                {move || draft.with(|d| s(d, "type") == "dropdown").then(|| view! {
                    <div><label class="label" for="nf-opts">"Options (one per line)"</label>
                        <textarea id="nf-opts" class="textarea" rows="3" prop:value=move || draft.with(|d| arr(d, "options").iter().filter_map(|o| o.as_str().map(String::from)).collect::<Vec<_>>().join("\n"))
                            on:input=move |e| { let v: Vec<String> = event_target_value(&e).split('\n').map(|x| x.chars().take(60).collect()).take(30).collect(); draft.update(|d| d["options"] = json!(v)); }></textarea></div>
                })}
                <div><label class="label" for="nf-applies">"Applies to"</label>
                    <select id="nf-applies" class="input" on:change=move |e| { let v = event_target_value(&e); draft.update(|d| d["clients"] = if v == "all" { json!("all") } else { json!([v]) }); }>
                        <option value="all" selected=draft.with_untracked(|d| d["clients"] == "all")>"All clients"</option>
                        {clients.iter().map(|c| { let id = s(c, "id"); let sel = draft.with_untracked(|d| d["clients"].as_array().and_then(|a| a.first()).and_then(|x| x.as_str()) == Some(id.as_str())); view! { <option value=id selected=sel>{format!("{} only", s(c, "name"))}</option> } }).collect_view()}
                    </select></div>
                <div class="flex flex-col">
                    {toggles.into_iter().map(|(k, label)| view! {
                        <div class="flex items-center gap-3 min-h-11 text-xs leading-[1.5] text-muted"><span class="flex-1">{label}</span>
                            <Toggle on=Signal::derive(move || draft.with(|d| b(d, k))) label=label on_change=Callback::new(move |v: bool| draft.update(|d| d[k] = json!(v))) /></div>
                    }).collect_view()}
                </div>
                <div class="flex flex-wrap justify-end gap-2 pt-1">
                    {is_edit.then(|| view! { <button type="button" class="btn-ghost btn-sm text-delayed mr-auto" on:click=move |_| if let Some(id) = editing.get_untracked() { remove.run(id) }>"Remove"</button> })}
                    <button type="button" class="btn-tonal btn-sm" on:click=move |_| close.run(())>"Cancel"</button>
                    <button type="submit" class="btn-primary btn-sm">{if is_edit { "Update field" } else { "Add field" }}</button>
                </div>
            </form>
        </Modal>
    }.into_any()
}

fn rate_modal(rate: Option<Value>, close: Callback<()>, save: Callback<Value>) -> AnyView {
    let r0 = rate.clone().unwrap_or(Value::Null);
    let name = RwSignal::new(s(&r0, "name"));
    let pct = RwSignal::new(if rate.is_some() { r0["pct"].as_f64().map(crate::settings_ws::js_num).unwrap_or_default() } else { "20".into() });
    let exempt = RwSignal::new(rate.is_some() && r0["pct"].is_null());
    let applies = RwSignal::new(s(&r0, "appliesTo"));
    let desc = RwSignal::new(s(&r0, "desc"));
    let ok = Signal::derive(move || !name.get().trim().is_empty() && (exempt.get() || pct.with(|p| !p.trim().is_empty() && p.trim().parse::<f64>().is_ok_and(|n| (0.0..=100.0).contains(&n)))));
    let title = match &rate { Some(r) => format!("Edit {}", s(r, "name")), None => "Add tax rate".into() };
    let is_edit = rate.is_some();
    let (is_default, on) = (b(&r0, "isDefault"), rate.as_ref().map(|r| b(r, "on")).unwrap_or(true));
    let submit = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        if !ok.get_untracked() { return; }
        let p = if exempt.get_untracked() { Value::Null } else { json!(pct.get_untracked().trim().parse::<f64>().unwrap_or(0.0)) };
        save.run(json!({ "id": "", "name": name.get_untracked().trim(), "pct": p, "appliesTo": applies.get_untracked().trim(), "desc": desc.get_untracked().trim(), "isDefault": is_default, "on": on }));
    };
    let input = move |id: &'static str, sig: RwSignal<String>, max: &'static str, ph: &'static str| view! {
        <input id=id class="input" maxlength=max placeholder=ph prop:value=move || sig.get() on:input=move |e| sig.set(event_target_value(&e)) />
    };
    view! {
        <Modal title=title description="Changes apply to new invoice lines after you save. Sent invoices keep their VAT.".to_string() size="520" close=close>
            <form class="flex flex-col gap-3" on:submit=submit>
                <div><label class="label" for="vr-name">"Name"</label>{input("vr-name", name, "60", "Standard (UK)")}</div>
                <div class="grid grid-cols-2 gap-3 items-end">
                    <div><label class="label" for="vr-pct">"Rate %"</label>
                        <input id="vr-pct" class="input" inputmode="decimal" disabled=move || exempt.get() prop:value=move || if exempt.get() { String::new() } else { pct.get() } on:input=move |e| pct.set(event_target_value(&e)) /></div>
                    <label class="flex items-center gap-2 min-h-11 text-sm cursor-pointer"><input type="checkbox" class="size-5 accent-[#1268dc]" prop:checked=move || exempt.get() on:change=move |e| exempt.set(event_target_checked(&e)) />"Exempt (no VAT)"</label>
                </div>
                <div><label class="label" for="vr-applies">"Applies to"</label>{input("vr-applies", applies, "80", "UK clients")}</div>
                <div><label class="label" for="vr-desc">"Hint in the VAT picker"</label>{input("vr-desc", desc, "80", "UK default")}</div>
                <div class="flex flex-wrap justify-end gap-2 pt-1">
                    <button type="button" class="btn-tonal btn-sm" on:click=move |_| close.run(())>"Cancel"</button>
                    <button type="submit" class="btn-primary btn-sm" disabled=move || !ok.get()>{if is_edit { "Update rate" } else { "Add rate" }}</button>
                </div>
            </form>
        </Modal>
    }.into_any()
}

// ───────────── Trading names ─────────────

const APPEARS: [&str; 6] = [
    "Client portal invite",
    "Contract emails: request, reminder, signing code, completed",
    "Contract PDFs: logo, colours and legal footer",
    "Invoice emails",
    "Client notifications: mentions, comments, messages",
    "Password, sign-in and two-factor emails",
];
fn preset_name(k: &str) -> &'static str { if k == "rombipixel" { "Rombi Pixel" } else { "Fintech Den™" } }
fn hex_ok(x: &str) -> bool { x.len() == 7 && x.starts_with('#') && x[1..].chars().all(|c| c.is_ascii_hexdigit()) }
fn contrast(a: &str, c: &str) -> f64 {
    if !hex_ok(a) || !hex_ok(c) { return 1.0; }
    let lum = |h: &str| {
        let v: Vec<f64> = [1, 3, 5].iter().map(|i| u8::from_str_radix(&h[*i..*i + 2], 16).unwrap_or(0) as f64 / 255.0)
            .map(|c| if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }).collect();
        0.2126 * v[0] + 0.7152 * v[1] + 0.0722 * v[2]
    };
    let (x, y) = (lum(a), lum(c));
    let (hi, lo) = if x > y { (x, y) } else { (y, x) };
    (hi + 0.05) / (lo + 0.05)
}
fn blank_form() -> Value {
    json!({
        "name": "", "kind": "TRADING", "brandColor": "#1530A7", "senderName": "", "fromAddress": "", "replyTo": "", "website": "", "sendingDomain": "",
        "legalFooter": format!("… is a trading name of {LEGAL_NAME}, Co. No. {LEGAL_NUMBER}. {LEGAL_ADDRESS}"),
        "poweredBy": true, "isDefault": false, "logoName": null, "logoPreview": null,
    })
}
fn to_form(r: &Value) -> Value {
    let mut f = json!({});
    for k in ["id", "name", "kind", "brandColor", "senderName", "fromAddress", "replyTo", "legalFooter", "website", "sendingDomain", "poweredBy", "isDefault", "logoName"] { f[k] = r[k].clone(); }
    f["logoPreview"] = r["logoVersion"].as_str().map(|v| json!(format!("/api/brand/{}/logo?v={v}", s(r, "id")))).unwrap_or(Value::Null);
    f
}
fn verified(dns: &Value) -> usize { ["spf", "dkim", "dmarc"].iter().filter(|k| dns[**k] == "VERIFIED").count() }
fn dns_records(domain: &str, spf: &str, selector: Option<&str>) -> Vec<(&'static str, &'static str, String, String)> {
    let hostinger = spf.contains("hostinger");
    let dkim = match selector {
        Some(sel) if !sel.starts_with("hostingermail") => ("dkim", "TXT", format!("{sel}._domainkey"), "Published by your mail provider · found".to_string()),
        _ if hostinger => ("dkim", "CNAME", "hostingermail-a._domainkey (and -b, -c)".to_string(), "hostingermail-a.dkim.mail.hostinger.com · added by Hostinger Email".to_string()),
        _ => ("dkim", "TXT", "omx._domainkey".to_string(), "v=DKIM1; k=rsa; p=<public key from your mail provider>".to_string()),
    };
    vec![
        ("spf", "TXT", "@".into(), format!("v=spf1 include:{spf} ~all")),
        dkim,
        ("dmarc", "TXT", "_dmarc".into(), format!("v=DMARC1; p=quarantine; rua=mailto:dmarc@{domain}")),
    ]
}
fn dns_state(st: &str) -> (&'static str, &'static str) {
    match st { "VERIFIED" => ("Verified", "tag-done"), "WAITING" => ("Waiting", "tag-warning"), "MISSING" => ("Not found", "tag-delayed"), _ => ("Not set up", "tag-warning") }
}
fn ago(iso: &str) -> String {
    let m = ((js_sys::Date::now() - ui::ms(iso)) / 60000.0).round().max(0.0) as i64;
    if m < 1 { "less than a minute ago".into() } else if m < 60 { format!("{m} minute{} ago", if m == 1 { "" } else { "s" }) }
    else if m < 1440 { let h = m / 60; format!("about {h} hour{} ago", if h == 1 { "" } else { "s" }) } else { let d = m / 1440; format!("{d} day{} ago", if d == 1 { "" } else { "s" }) }
}

#[component]
pub fn TradingNames() -> impl IntoView {
    let data: Data = LocalResource::new(|| api::get::<Value>("/api/settings/trading-names"));
    let selected = RwSignal::new(None::<String>);
    let first = StoredValue::new(true);
    view! {
        {move || data.get().map(|r| match r {
            Ok(d) => {
                let names = arr(&d, "names");
                let valid = selected.get_untracked().is_some_and(|id| names.iter().any(|n| s(n, "id") == id));
                if first.get_value() || !valid {
                    first.set_value(false);
                    selected.set(names.iter().find(|n| s(n, "kind") == "TRADING").or(names.first()).map(|n| s(n, "id")));
                }
                trading_page(d, data, selected)
            }
            Err(e) => load_error(e),
        })}
    }
}

fn trading_page(d: Value, data: Data, selected_id: RwSignal<Option<String>>) -> AnyView {
    let names = StoredValue::new(arr(&d, "names"));
    let spf = s(&d, "spfInclude");
    let fallback = s(&d, "fallbackFrom");
    let omnexiar: Vec<String> = arr(&d, "omnexiarClients").iter().filter_map(|x| x.as_str().map(String::from)).collect();
    let presets: Vec<String> = arr(&d, "presets").iter().filter_map(|x| x.as_str().map(String::from)).collect();
    let selected = Memo::new(move |_| { let id = selected_id.get(); names.with_value(|ns| ns.iter().find(|n| Some(s(n, "id")) == id).cloned()) });
    let form = RwSignal::new(selected.get_untracked().map(|n| to_form(&n)));
    let editor = RwSignal::new(false);
    let pending = RwSignal::new(false);
    let uploading = RwSignal::new(false);
    let ask = RwSignal::new(None::<Ask>);
    let view_form = Memo::new(move |_| form.get().or_else(|| selected.get().map(|n| to_form(&n))));
    let set = move |k: &'static str, v: Value| form.update(|f| { if f.is_none() { *f = view_form.get_untracked(); } if let Some(f) = f { f[k] = v; } });
    let select = move |id: String| { selected_id.set(Some(id.clone())); form.set(names.with_value(|ns| ns.iter().find(|n| s(n, "id") == id).map(to_form))); };
    let pick = move |id: Option<String>| {
        match id {
            None => { selected_id.set(None); form.set(Some(blank_form())); }
            Some(id) => select(id),
        }
        editor.set(true);
    };
    let cancel = Callback::new(move |_| {
        editor.set(false);
        match selected.get_untracked() {
            Some(n) => form.set(Some(to_form(&n))),
            None => {
                let back = names.with_value(|ns| ns.iter().find(|n| s(n, "kind") == "TRADING").or(ns.first()).cloned());
                selected_id.set(back.as_ref().map(|n| s(n, "id")));
                form.set(back.map(|n| to_form(&n)));
            }
        }
    });
    let save = Callback::new(move |_| {
        let Some(f) = view_form.get_untracked() else { return };
        let mut body = json!({});
        for k in ["name", "kind", "brandColor", "senderName", "fromAddress", "replyTo", "legalFooter", "website", "sendingDomain", "poweredBy", "isDefault"] { body[k] = f[k].clone(); }
        if f["id"].is_string() { body["id"] = f["id"].clone(); }
        if f.get("logoRef").is_some() { body["logoRef"] = f["logoRef"].clone(); }
        pending.set(true);
        spawn_local(async move {
            if let Some(v) = act("/api/settings/trading-names", &body, None).await {
                if let Some(id) = v["id"].as_str() { selected_id.set(Some(id.to_string())); }
                editor.set(false);
                form.set(None);
                data.refetch();
            }
            pending.set(false);
        });
    });
    let add_preset = move |p: String| {
        pending.set(true);
        spawn_local(async move {
            if let Some(v) = act("/api/settings/trading-names/preset", &json!({ "preset": p }), None).await {
                selected_id.set(v["id"].as_str().map(String::from));
                form.set(None);
                data.refetch();
            }
            pending.set(false);
        });
    };
    let remove = move || {
        let Some(n) = selected.get_untracked() else { return };
        let count = arr(&n, "clients").len();
        let (id, name) = (s(&n, "id"), s(&n, "name"));
        let body = if count > 0 { format!("{count} {} to Omnexiar. Contracts already sent keep their brand.", if count == 1 { "client moves" } else { "clients move" }) } else { "Contracts already sent keep their brand.".into() };
        let n2 = name.clone();
        ask.set(Some(Ask { title: format!("Remove {name}?"), body, label: "Remove", danger: true, then: Callback::new(move |_| {
            let (id, n2) = (id.clone(), n2.clone());
            spawn_local(async move {
                if act(&format!("/api/settings/trading-names/{id}/remove"), &json!({}), Some(&format!("{n2} removed"))).await.is_some() {
                    editor.set(false); selected_id.set(None); form.set(None); data.refetch();
                }
            });
        }) }));
    };
    let on_logo = move |file: web_sys::File| {
        if file.size() > 1024.0 * 1024.0 { crate::settings::tt().error("Logos can be up to 1 MB."); return; }
        uploading.set(true);
        spawn_local(async move {
            let name: String = file.name().chars().take(200).collect();
            let header = String::from(js_sys::encode_uri_component(&name));
            let r = api::post_file::<Value>("/api/contracts/branding?kind=logo", &file, &header).await;
            uploading.set(false);
            match r {
                Ok(v) => {
                    let rf = s(&v, "ref");
                    set("logoRef", json!(rf.clone()));
                    set("logoName", v["name"].clone());
                    set("logoPreview", json!(format!("/api/contracts/branding/file?ref={}", String::from(js_sys::encode_uri_component(&rf)))));
                }
                Err(e) if e.signed_out() => {}
                Err(e) => crate::settings::tt().error(if e.error.is_empty() { "Upload failed. Try again.".to_string() } else { e.error }),
            }
        });
    };

    let show_editor = Memo::new(move |_| editor.get() && view_form.with(|f| f.is_some()));
    // Your names
    let omnexiar_sub = format!("Used when a client has no trading name · sends as Omnexiar <{fallback}>{}", if omnexiar.is_empty() { String::new() } else { format!(" · {}", omnexiar.join(", ")) });
    let name_row = move |mark: AnyView, name: String, tag: AnyView, sub: String, edit: Option<String>| view! {
        <div class=format!("{LIST_ROW} gap-4")>
            {mark}
            <div class="flex-1 min-w-0 flex flex-col gap-1">
                <p class="flex flex-wrap items-center gap-2 text-sm leading-[1.5] font-semibold">{name.clone()}{tag}</p>
                <p class="text-xs leading-[1.5] text-muted break-words">{sub}</p>
            </div>
            {edit.map(|id| { let id2 = id.clone(); let id3 = id.clone(); view! {
                <button type="button" on:click=move |_| pick(Some(id.clone())) aria-label=format!("Edit {name}") aria-pressed=move || (selected_id.get().as_deref() == Some(id3.as_str())).to_string()
                    class=move || format!("size-control shrink-0 grid place-items-center rounded-full hover:text-fg hover:bg-hover {}", if selected_id.get().as_deref() == Some(id2.as_str()) { "text-brand-text" } else { "text-muted" })>
                    <Svg html=lucide(ui::lucide::PENCIL, "size-4") />
                </button>
            } })}
        </div>
    }.into_any();
    let rows = names.get_value().into_iter().map(|n| {
        let legal = s(&n, "kind") == "LEGAL";
        let clients: Vec<String> = arr(&n, "clients").iter().filter_map(|x| x.as_str().map(String::from)).collect();
        let sub = format!("{}sends as {} <{}>{}", if legal { format!("{LEGAL_NAME} · ") } else { String::new() }, s(&n, "senderName"), s(&n, "fromAddress"),
            if clients.is_empty() { " · no clients yet".to_string() } else { format!(" · {}", clients.join(", ")) });
        let tag = view! { <span class=if legal { "tag-neutral" } else { "tag-progress" }>{if legal { "Legal name" } else { "Trading name" }}</span> }.into_any();
        name_row(crate::contracts::editor::brand_mark(&n, 48, "rounded-[10px]").into_any(), s(&n, "name"), tag, sub, Some(s(&n, "id")))
    }).collect_view();
    let preset_row = (!presets.is_empty()).then(|| view! {
        <div class=format!("{LIST_ROW} flex-wrap")>
            <p class="flex-1 min-w-[200px] text-xs leading-[1.5] text-muted">"Add a ready-made name with its logo, colours, sender and legal footer."</p>
            {presets.iter().cloned().map(|p| { let label = preset_name(&p); view! { <button type="button" class="btn-secondary btn-sm" disabled=move || pending.get() on:click=move |_| add_preset(p.clone())><Svg html=lucide(PLUS, "size-3.5") />{label}</button> } }).collect_view()}
        </div>
    });

    // Sending domain + where it appears (for the selected name)
    let spf2 = spf.clone();
    let fallback2 = fallback.clone();
    let domain_section = move || selected.get().map(|sel| {
        let domain = s(&sel, "sendingDomain");
        let (sender, from, name) = (s(&sel, "senderName"), s(&sel, "fromAddress"), s(&sel, "name"));
        let dns = sel["dns"].clone();
        let title = if domain.is_empty() { "Sending domain".to_string() } else { format!("Sending domain · {domain}") };
        let desc = if domain.is_empty() { format!("Add a sending domain in the editor so {sender} emails can come from {from}.") } else { format!("Add these records where {domain} is hosted so {sender} emails reach the inbox, not spam.") };
        let mut sec = Sec::new(title).desc(desc).body("py-2 gap-0");
        if !domain.is_empty() {
            let v = verified(&dns);
            sec = sec.action(view! { <span class=if v == 3 { "tag-done" } else { "tag-warning" }>{if dns.is_object() { format!("{v} of 3 verified") } else { "Not set up".into() }}</span> });
        }
        let id = s(&sel, "id");
        let mailbox = s(&sel, "mailbox");
        let records = (!domain.is_empty()).then(|| {
            let recs = dns_records(&domain, &spf2, dns["dkimSelector"].as_str()).into_iter().map(|(key, ty, nm, val)| {
                let (label, cls) = dns_state(dns[key].as_str().unwrap_or("NONE"));
                view! {
                    <tr class="border-b border-line align-middle">
                        <td class="py-3.5 pr-3 text-sm">{ty}</td>
                        <td class="py-3.5 pr-3 text-sm break-all">{nm}</td>
                        <td class="py-3.5 pr-3 text-muted break-all font-mono text-xs select-all">{val}</td>
                        <td class="py-3.5"><span class=cls>{label}</span></td>
                    </tr>
                }
            }).collect_view();
            let checked = sel["dnsCheckedAt"].as_str().map(|t| format!("Last checked {}", ago(t))).unwrap_or_else(|| "Not checked yet".into());
            let id = id.clone();
            let (sender2, from2, fb) = (sender.clone(), from.clone(), fallback2.clone());
            view! {
                <div class="overflow-x-auto">
                    <table class="w-full min-w-[520px] text-xs leading-[1.5]">
                        <thead><tr class="text-left text-faint border-b border-line">
                            <th scope="col" class="font-semibold py-3.5 pr-3 w-[72px]">"Type"</th><th scope="col" class="font-semibold py-3.5 pr-3 w-[160px]">"Name"</th>
                            <th scope="col" class="font-semibold py-3.5 pr-3">"Value"</th><th scope="col" class="font-semibold py-3.5 w-[96px]">"Status"</th>
                        </tr></thead>
                        <tbody>{recs}</tbody>
                    </table>
                </div>
                <div class="flex flex-col gap-3 py-3.5">
                    <div class="flex flex-wrap items-center gap-3">
                        <button type="button" class="btn-secondary btn-sm" disabled=move || pending.get()
                            on:click=move |_| { let id = id.clone(); pending.set(true); spawn_local(async move { if act(&format!("/api/settings/trading-names/{id}/check-dns"), &json!({}), None).await.is_some() { data.refetch(); } pending.set(false); }); }>"Check again"</button>
                        <span class="text-xs text-muted">{checked}</span>
                    </div>
                    <p class="text-xs leading-[1.5] text-muted">{if spf2.contains("hostinger") {
                        "With Hostinger Email there is no DKIM key to copy: Hostinger adds the hostingermail-a, -b and -c records and keeps the keys up to date. Other providers' keys (Proton, Google, Microsoft) are recognised too."
                    } else { "The DKIM key comes from your mail provider: copy it from there into this record." }}</p>
                </div>
                <div class=format!("{LIST_ROW} flex-wrap items-start border-t")>
                    <div class="flex-1 min-w-[220px] flex flex-col gap-1">
                        <p class="text-sm leading-[1.5] font-semibold">{format!("Mailbox for {from2}")}</p>
                        {match mailbox.as_str() {
                            "OWN" => view! { <p class="text-xs leading-[1.5] text-muted">{format!("{sender2} emails are sent from {from2}.")}</p> }.into_any(),
                            "MAIN" => view! { <p class="text-xs leading-[1.5] text-muted">{format!("This is the app's main mailbox, so {sender2} emails already come from {from2}. Nothing else to set up.")}</p> }.into_any(),
                            _ => view! {
                                <p class="text-xs leading-[1.5] text-muted">{format!("To send from {from2}, the app needs this mailbox's password. Until it's added, {sender2} emails come from {fb} with {sender2} as the sender name, and replies go to {from2}.")}</p>
                                <p class="text-xs leading-[1.5] text-muted"><A href="/settings/integrations#email" attr:class="font-semibold text-brand hover:underline">"Add this mailbox's login"</A></p>
                            }.into_any(),
                        }}
                    </div>
                    <span class=if mailbox == "NONE" { "tag-warning" } else { "tag-done" }>{match mailbox.as_str() { "OWN" => "Login set", "MAIN" => "Main mailbox", _ => "Password needed" }}</span>
                </div>
            }
        });
        let others = names.with_value(|ns| ns.iter().filter(|n| s(n, "id") != id && !s(n, "sendingDomain").is_empty()).cloned().collect::<Vec<_>>()).into_iter().map(|n| {
            let v = verified(&n["dns"]);
            let nid = s(&n, "id");
            view! {
                <div class=format!("{LIST_ROW} flex-wrap border-t first:border-t-0")>
                    <div class="flex-1 min-w-[200px]">
                        <p class="text-sm leading-[1.5] font-semibold">{format!("{} · {}", s(&n, "sendingDomain"), s(&n, "name"))}</p>
                        <p class="text-xs leading-[1.5] text-muted">{format!("Needs the same three records for {}.", s(&n, "fromAddress"))}</p>
                    </div>
                    <span class=if v == 3 { "tag-done" } else { "tag-warning" }>{if n["dns"].is_object() { format!("{v} of 3 verified") } else { "Not set up".into() }}</span>
                    <button type="button" class="btn-secondary btn-sm" on:click=move |_| select(nid.clone())>"Show records"</button>
                </div>
            }
        }).collect_view();
        let plain = name.replace('™', "");
        view! {
            {sec.render(view! { {records} {others} })}
            {Sec::new(format!("Where {plain} appears")).desc(format!("For clients set to {plain}.")).render(view! {
                <ul class="flex flex-col gap-3">
                    {APPEARS.iter().map(|a| view! { <li class="flex items-center gap-2.5 text-sm leading-[1.5]"><Svg html=lucide(CHECK_CIRCLE_2, "size-4 text-subtle shrink-0") />{*a}</li> }).collect_view()}
                </ul>
            })}
        }
    });

    // Email preview
    let preview = move || view_form.get().map(|f| {
        let sel = selected.get();
        let brand = if hex_ok(&s(&f, "brandColor")) { s(&f, "brandColor") } else { "#1530A7".into() };
        let color = |k: &str, d: &str| sel.as_ref().map(|x| s(x, k)).filter(|x| !x.is_empty()).unwrap_or_else(|| d.to_string());
        let (navy, body, line) = (color("navyColor", "#0A1F44"), color("bodyColor", "#424B5A"), color("lineColor", "#E4E7EC"));
        let client = sel.as_ref().and_then(|x| arr(x, "clients").first().and_then(|c| c.as_str().map(String::from))).unwrap_or_else(|| "your client".into());
        let who = [s(&f, "senderName"), s(&f, "name")].into_iter().find(|x| !x.is_empty()).unwrap_or_else(|| "your company".into());
        let today = ui::d_mmm(&js_sys::Date::new_0().to_iso_string().as_string().unwrap_or_default());
        let name = s(&f, "name");
        Sec::new("Email preview").desc(format!("What {client} sees when you send a contract.")).render(view! {
            <div class="rounded-xl bg-white p-5 flex flex-col gap-3 font-outfit" style=format!("color:{body}")>
                {match f["logoPreview"].as_str() {
                    Some(src) => view! { <img src=src.to_string() alt=name.clone() class="h-5 w-auto self-start object-contain" /> }.into_any(),
                    None => view! { <span class="text-sm font-bold" style=format!("color:{navy}")>{if name.is_empty() { "Your name".to_string() } else { name.clone() }}</span> }.into_any(),
                }}
                <p class="text-base leading-[1.35] font-bold" style=format!("color:{navy}")>"Please sign “Website redesign agreement”"</p>
                <p class="text-xs leading-[1.5]">{format!("{who} has asked for your signature on {today}.")}</p>
                <span class="self-start rounded-md px-4 py-2 text-xs font-semibold text-white" style=format!("background:{brand}")>"Review and sign"</span>
                <div class="h-px" style=format!("background:{line}") aria-hidden="true"></div>
                <p class="text-xs leading-[1.5]">{s(&f, "legalFooter")}</p>
                {b(&f, "poweredBy").then(|| view! { <p class="text-xs leading-[1.5]">"Client portal by Omnexiar"</p> })}
            </div>
        })
    });

    view! {
        {header("Trading names", format!("The names and logos clients see on emails, contracts and invoices. {LEGAL_NAME} stays the legal company on all of them. Owner only.").into_any(), Some(view! {
            {owner_only()}
            <button type="button" class="btn-secondary btn-sm" on:click=move |_| pick(None)><Svg html=lucide(PLUS, "size-3.5") />"Add trading name"</button>
            <button type="button" class="btn-primary btn-sm" on:click=move |_| save.run(()) disabled=move || view_form.with(|f| f.is_none()) || pending.get()>{move || if pending.get() { "Saving…" } else { "Save changes" }}</button>
        }.into_any()))}
        {Sec::new("Your names").list().desc("Pick one for each client in People → Clients. Clients with none use Omnexiar.").render(view! {
            {name_row(crate::contracts::editor::brand_mark(&json!({ "id": null, "name": "Omnexiar" }), 48, "rounded-[10px]").into_any(), "Omnexiar".into(), view! { <span class="tag-neutral">"Default"</span> }.into_any(), omnexiar_sub, None)}
            {rows}
            {preset_row}
            <div class=format!("{LIST_ROW} items-start text-xs leading-[1.5] text-muted")><Svg html=icon(si::LOCK_FILL16, "size-3.5 mt-0.5 shrink-0 text-subtle") />"Emails to your own team always use Omnexiar. Every email to a client, including sign-in, password and two-factor emails, uses the trading name you pick for that client."</div>
        })}
        {domain_section}
        {preview}
        {move || show_editor.get().then(|| trading_editor(view_form, set, cancel, save, pending, uploading, Callback::new(move |_| remove()), Callback::new(on_logo)))}
        {ask_view(ask)}
    }.into_any()
}

#[allow(clippy::too_many_arguments)]
fn trading_editor(f: Memo<Option<Value>>, set: impl Fn(&'static str, Value) + Copy + Send + Sync + 'static, cancel: Callback<()>, save: Callback<()>, pending: RwSignal<bool>, uploading: RwSignal<bool>, remove: Callback<()>, on_logo: Callback<web_sys::File>) -> AnyView {
    let get = move |k: &'static str| f.with(|x| x.as_ref().map(|x| s(x, k)).unwrap_or_default());
    let flag = move |k: &'static str| f.with(|x| x.as_ref().is_some_and(|x| b(x, k)));
    let f0 = f.get_untracked().unwrap_or(Value::Null);
    let title = if s(&f0, "name").is_empty() { "New trading name".to_string() } else { s(&f0, "name") };
    let desc = if s(&f0, "kind") == "LEGAL" { format!("The legal company name, {LEGAL_NAME}.") } else { format!("A trading name of {LEGAL_NAME}.") };
    let has_id = f0["id"].is_string();
    let field = move |id: &'static str, key: &'static str, label: &'static str, ty: &'static str, max: &'static str, ph: &'static str| view! {
        <div><label class="label" for=id>{label}</label>
            <input id=id type=ty class="input" maxlength=max placeholder=ph prop:value=move || get(key) on:input=move |e| set(key, json!(event_target_value(&e))) /></div>
    };
    let file_ref = NodeRef::<leptos::html::Input>::new();
    let ratio = Signal::derive(move || { let c = get("brandColor"); if hex_ok(&c) { contrast(&c, "#FFFFFF") } else { 1.0 } });
    let aa = Signal::derive(move || ratio.get() >= 4.5);
    let swatch = move || { let c = get("brandColor"); if hex_ok(&c) { c } else { "#1530A7".into() } };
    view! {
        <Modal title=title description=desc size="600" close=cancel>
            <form class="flex flex-col gap-4" on:submit=move |e| { e.prevent_default(); save.run(()); }>
                <fieldset class="flex flex-col gap-1.5">
                    <legend class="label">"Type"</legend>
                    <div class="seg w-full" role="radiogroup" aria-label="Type">
                        {[("TRADING", "Trading name"), ("LEGAL", "Legal name")].into_iter().map(|(k, l)| view! {
                            <button type="button" role="radio" aria-checked=move || (get("kind") == k).to_string() on:click=move |_| set("kind", json!(k))
                                class=move || format!("seg-item flex-1 {}", if get("kind") == k { "seg-on" } else { "" })>{l}</button>
                        }).collect_view()}
                    </div>
                </fieldset>
                <div><label class="label" for="tn-name">"Display name"</label>
                    <input id="tn-name" class="input" maxlength="60" required placeholder="Fintech Den™" prop:value=move || get("name") on:input=move |e| set("name", json!(event_target_value(&e))) /></div>
                <div class="flex flex-col gap-1.5">
                    <span class="label mb-0">"Logo"</span>
                    <div class="flex items-center gap-4">
                        <span class="h-14 w-36 shrink-0 rounded-lg bg-white grid place-items-center overflow-hidden px-3">
                            {move || match f.with(|x| x.as_ref().and_then(|x| x["logoPreview"].as_str().map(String::from))) {
                                Some(src) => view! { <img src=src alt=format!("{} logo", get("name")) class="max-h-8 max-w-full object-contain" /> }.into_any(),
                                None => view! { <span class="text-xs font-semibold text-[#0A1F44]">{move || { let n = get("name"); if n.is_empty() { "No logo".to_string() } else { n } }}</span> }.into_any(),
                            }}
                        </span>
                        <span class="flex-1 min-w-0 text-xs leading-[1.5] text-muted">
                            <span class="block text-fg truncate">{move || { let n = get("logoName"); if n.is_empty() { "No logo yet".to_string() } else { n } }}</span>"PNG, up to 1 MB. Shown on white."
                        </span>
                        <button type="button" class="btn-secondary btn-sm" disabled=move || uploading.get() on:click=move |_| if let Some(i) = file_ref.get() { i.click(); }>
                            {move || if uploading.get() { "Uploading…" } else if f.with(|x| x.as_ref().is_some_and(|x| x["logoPreview"].is_string())) { "Replace" } else { "Upload" }}
                        </button>
                        <input node_ref=file_ref type="file" accept="image/png" class="sr-only" tabindex="-1" aria-label="Upload a logo"
                            on:change=move |_| if let Some(i) = file_ref.get() { if let Some(file) = i.files().and_then(|l| l.get(0)) { on_logo.run(file); } i.set_value(""); } />
                    </div>
                </div>
                <div class="flex flex-col gap-1.5">
                    <label class="label mb-0" for="tn-color">"Brand colour"</label>
                    <div class="flex items-center gap-2">
                        <label class="relative size-[35px] shrink-0 rounded-lg cursor-pointer overflow-hidden" style=move || format!("background:{}", swatch())>
                            <span class="sr-only">"Pick a colour"</span>
                            <input type="color" class="absolute inset-0 opacity-0 cursor-pointer" prop:value=swatch on:input=move |e| set("brandColor", json!(event_target_value(&e).to_uppercase())) />
                        </label>
                        <input id="tn-color" class="input flex-1" maxlength="7" prop:value=move || get("brandColor") on:input=move |e| set("brandColor", json!(event_target_value(&e).trim().to_string())) aria-describedby="tn-color-ratio" />
                    </div>
                    <p id="tn-color-ratio" class="flex items-center gap-2 text-xs leading-[1.5] text-muted">
                        <span class=move || if aa.get() { "tag-done" } else { "tag-delayed" }>{move || if aa.get() { "Passes AA" } else { "Fails AA" }}</span>
                        {move || format!("White button text on this colour: {:.1} : 1", ratio.get())}
                    </p>
                </div>
                {field("tn-sender", "senderName", "Sender name", "text", "60", "Fintech Den")}
                {field("tn-from", "fromAddress", "From address", "email", "160", "contact@fintechden.com")}
                {field("tn-reply", "replyTo", "Reply-to", "email", "160", "contact@fintechden.com")}
                <div><label class="label" for="tn-domain-in">"Sending domain"</label>
                    <input id="tn-domain-in" class="input" maxlength="120" placeholder="fintechden.com" prop:value=move || get("sendingDomain") on:input=move |e| set("sendingDomain", json!(event_target_value(&e).trim().to_string())) /></div>
                <div>
                    <label class="label" for="tn-footer">"Legal footer"</label>
                    <textarea id="tn-footer" class="textarea min-h-[92px]" maxlength="400" prop:value=move || get("legalFooter") on:input=move |e| set("legalFooter", json!(event_target_value(&e))) aria-describedby="tn-footer-hint"></textarea>
                    <p id="tn-footer-hint" class="text-xs leading-[1.5] text-muted mt-1.5">"Required by UK law when you trade under another name."</p>
                </div>
                <div class="flex flex-col">
                    <label class="flex items-center gap-3 min-h-11 text-xs leading-[1.5] text-muted cursor-pointer">
                        <span class="flex-1">"Add “Client portal by Omnexiar” under the footer"</span>
                        <Toggle on=Signal::derive(move || flag("poweredBy")) label="Add Client portal by Omnexiar under the footer" on_change=Callback::new(move |v: bool| set("poweredBy", json!(v))) />
                    </label>
                    <label class="flex items-center gap-3 min-h-11 text-xs leading-[1.5] text-muted cursor-pointer">
                        <span class="flex-1">"Use for new clients by default"</span>
                        <Toggle on=Signal::derive(move || flag("isDefault")) label="Use for new clients by default" on_change=Callback::new(move |v: bool| set("isDefault", json!(v))) />
                    </label>
                </div>
                <div class="flex flex-wrap justify-end gap-2 pt-1">
                    {has_id.then(|| view! { <button type="button" class="btn-ghost btn-sm text-delayed mr-auto" on:click=move |_| remove.run(()) disabled=move || pending.get()>"Remove"</button> })}
                    <button type="submit" class="btn-primary btn-sm" disabled=move || pending.get() || uploading.get()>{move || if pending.get() { "Saving…" } else { "Save trading name" }}</button>
                </div>
            </form>
        </Modal>
    }.into_any()
}

// ───────────── Wise payments ─────────────

const PREFS: [(&str, &str, &str); 5] = [
    ("paymentLink", "Add a Wise payment link to every invoice", "Clients pay by bank transfer, card or their own Wise account"),
    ("autoMatch", "Match incoming Wise payments", "Invoices sent with “Mark as paid when the payment arrives” are paid when the reference has the invoice number"),
    ("partial", "Partial payments", "Keep the invoice open and show the balance due"),
    ("notify", "Notify on payment", "Owners and Finance get a notification"),
    ("convert", "Convert foreign payments", "Leave in the received currency (no auto-conversion)"),
];
const NOT_CONNECTED: &str = "Wise isn’t connected in this version.";

#[component]
pub fn Wise() -> impl IntoView {
    let data: Data = LocalResource::new(|| api::get::<Value>("/api/settings/wise"));
    view! {
        {move || data.get().map(|r| match r {
            Ok(d) => wise_page(d),
            Err(e) => load_error(e),
        })}
    }
}

fn account_lines(st: &Value, c: &str) -> (String, String, String) {
    let a = &st["accounts"][c];
    let name = s(st, "accountName");
    match c {
        "GBP" => ("GBP · UK account".into(), format!("Sort code {} · Account {}", s(a, "sortCode"), fm::last4(&s(a, "account"))), format!("{name}\nSort code {}\nAccount {}", s(a, "sortCode"), s(a, "account"))),
        "EUR" => { let iban = s(a, "iban"); ("EUR · IBAN".into(), format!("IBAN {} {} · BIC {}", iban.chars().take(4).collect::<String>(), fm::last4(&iban), s(a, "bic")), format!("{name}\nIBAN {iban}\nBIC {}", s(a, "bic"))) }
        _ => ("USD · ACH & wire".into(), format!("Routing {} · Account {}", fm::last4(&s(a, "routing")), fm::last4(&s(a, "account"))), format!("{name}\nRouting {}\nAccount {}", s(a, "routing"), s(a, "account"))),
    }
}

fn wise_page(d: Value) -> AnyView {
    let base = RwSignal::new(d["settings"].clone());
    let st = RwSignal::new(d["settings"].clone());
    let pending = RwSignal::new(false);
    let edit = RwSignal::new(None::<&'static str>);
    let dirty = Signal::derive(move || st.with(|x| base.with(|b0| x != b0)));
    let save = Callback::new(move |_| {
        pending.set(true);
        let body = st.get_untracked();
        spawn_local(async move {
            if act("/api/settings/wise", &body, None).await.is_some() { base.set(st.get_untracked()); }
            pending.set(false);
        });
    });
    let discard = Callback::new(move |_| st.set(base.get_untracked()));
    let status = d["status"].clone();
    let state = s(&status, "state");
    let connected = state == "connected";
    let (tag_cls, tag_text) = if connected { ("tag-done font-medium", "Connected") } else if state == "error" { ("tag-delayed font-medium", "Connection failed") } else { ("tag-warning font-medium", "Not connected") };
    let status_text = match state.as_str() {
        "connected" => format!("Read-only access to {}: balances are read live. Invoices print the bank details below, and Finance marks payments as received.", s(&status, "profileName")),
        "error" => format!("{} Until then invoices print the bank details below, and Finance marks payments as received by hand.", s(&status, "reason")),
        _ => "Connecting needs a Wise Business API token, added in Settings → Integrations & API keys. Until then invoices print the bank details below, and Finance marks payments as received by hand.".into(),
    };
    let not_connected = move |_| crate::settings::tt().error(NOT_CONNECTED);
    let payments = arr(&d, "payments");
    let m = d["matching"].clone();
    let token = b(&m, "token");
    let auto = b(&m, "autoMatch");
    let webhook = m["webhookUrl"].as_str().map(String::from);
    let matched30 = m["matched30"].as_i64().unwrap_or(0);
    let match_rows = [
        ("Wise API token", if token { "Saved" } else { "Add the token in Settings → Integrations & API keys" }.to_string(), if token { ("tag-done", "Set") } else { ("tag-warning", "Missing") }),
        ("Webhook from Wise", "Wise tells Omnexiar the moment money arrives".to_string(), ("tag-warning", "Not set up")),
        ("Payer’s reference", "Wise doesn’t share it with personal API tokens for UK and EEA accounts, so payments are suggested by payer and amount for you to confirm".to_string(), ("tag-neutral", "Not shared")),
        ("Last check", "Checked every 15 minutes".to_string(), ("tag-neutral", "Not yet")),
    ];
    let accounts = move || ["GBP", "EUR", "USD"].into_iter().map(|c| {
        let (title, line, copy) = st.with(|x| account_lines(x, c));
        let used = st.with(|x| s(&x["accounts"][c], "usedFor"));
        let t2 = title.clone();
        view! {
            <div class=LIST_ROW>
                <div class="flex-1 min-w-0">
                    <p class="text-sm leading-[1.5] font-semibold">{title.clone()}</p>
                    <p class="text-xs leading-[1.5] text-muted">{line}</p>
                    <p class="text-xs leading-[1.5] text-muted">"Used for: "{if used.is_empty() { view! { <span class="text-faint">"—"</span> }.into_any() } else { used.into_any() }}</p>
                </div>
                <button type="button" aria-label=format!("Edit {title}") class="size-11 grid place-items-center rounded-full text-muted hover:bg-hover hover:text-fg" on:click=move |_| edit.set(Some(c))><Svg html=lucide(ui::lucide::PENCIL, "size-4") /></button>
                <button type="button" aria-label=format!("Copy {t2} details") class="size-11 grid place-items-center rounded-full text-muted hover:bg-hover hover:text-fg" on:click=move |_| copy_text(&copy)><Svg html=lucide(ui::lucide::COPY, "size-4") /></button>
                <Toggle on=Signal::derive(move || st.with(|x| b(&x["accounts"][c], "on"))) label=format!("Print {title} on invoices") on_change=Callback::new(move |v: bool| st.update(|x| x["accounts"][c]["on"] = json!(v))) />
            </div>
        }
    }).collect_view();
    view! {
        {unsaved_guard(dirty)}
        {header("Wise payments", "Send invoices through Wise and receive payments straight into your Wise Business account. Owner only.".into_any(), Some(view! {
            {owner_only()}
            <button type="button" class="btn-primary btn-sm" disabled=move || !dirty.get() || pending.get() on:click=move |_| save.run(())>{move || if pending.get() { "Saving…" } else { "Save changes" }}</button>
        }.into_any()))}
        {Sec::new("Wise Business").desc("The account invoices are paid into.").render(view! {
            <div class="flex flex-wrap items-center gap-4">
                <span class="size-11 rounded-lg bg-surface-2 grid place-items-center text-sm font-semibold shrink-0" aria-hidden="true">"W"</span>
                <div class="flex-1 min-w-[220px]">
                    <p class="flex flex-wrap items-center gap-2 text-sm leading-[1.5] font-semibold">{move || format!("Wise Business · {}", st.with(|x| s(x, "accountName")))}<span class=tag_cls>{tag_text}</span></p>
                    <p class="text-xs leading-[1.5] text-muted">{status_text}</p>
                </div>
                {if state == "off" {
                    view! { <a href="/settings/integrations#wise" class="btn-secondary btn-sm shrink-0">"Add the token"</a> }.into_any()
                } else {
                    view! { <button type="button" class="btn-secondary btn-sm shrink-0" on:click=not_connected>"Check connection"</button> }.into_any()
                }}
            </div>
        })}
        <section class="flex flex-col gap-4" aria-labelledby="wise-bal-h">
            <div class="flex flex-col gap-1">
                <h2 id="wise-bal-h" class="text-base leading-[1.4] font-semibold max-md:text-[17px]">"Balances"</h2>
                <p class="text-xs leading-[1.5] text-muted max-md:text-[13px]">"Live from Wise."</p>
            </div>
            <div class="grid gap-4 sm:grid-cols-3">
                {["GBP", "EUR", "USD"].into_iter().map(|c| view! {
                    <article class="rounded-xl bg-surface p-5 flex flex-col gap-2">
                        <h3 class="text-xs leading-[1.5] text-muted">{format!("{c} balance")}</h3>
                        <p class="text-[28px] leading-[1.2] font-bold tracking-[-0.5px] text-faint">"—"</p>
                        <p class="text-xs leading-[1.5] text-faint">"Connect Wise to see balances"</p>
                    </article>
                }).collect_view()}
            </div>
        </section>
        {Sec::new("Account details on invoices").list().desc("The client’s currency decides which account details are printed on the invoice and PDF.").render(view! {
            {accounts}
            <div class=LIST_ROW>
                <div class="flex-1"><p class="text-sm leading-[1.5] font-semibold">"AED"</p><p class="text-xs leading-[1.5] text-muted">"Not opened in Wise yet"</p><p class="text-xs leading-[1.5] text-muted">"Used for: UAE clients"</p></div>
                <a href="https://wise.com/business" target="_blank" rel="noopener noreferrer" class="btn-tonal btn-sm">"Open in Wise"</a>
                <Toggle on=false disabled=true label="Print AED details on invoices" on_change=Callback::new(|_| {}) />
            </div>
        })}
        {Sec::new("Payments received").list()
            .desc(if connected { "Invoices paid. Wise payments that match an invoice are recorded on their own and show as Matched." } else { "Invoices marked paid by hand. Wise payments appear here once Wise is connected." })
            .action(view! { <A href="/finance" attr:class="btn-tonal btn-sm">"View all"</A> })
            .render(view! {
                {payments.is_empty().then(|| view! { <p class="py-3.5 text-xs text-muted">"No payments yet."</p> })}
                <ul class="flex flex-col">
                    {payments.iter().map(|p| {
                        let number = s(p, "number");
                        view! {
                            <li class=format!("{LIST_ROW} gap-4")>
                                <span class="w-14 shrink-0 text-xs text-muted">{p["paidAt"].as_str().map(ui::d_mmm).unwrap_or_default()}</span>
                                <div class="flex-1 min-w-0"><p class="text-sm leading-[1.5] font-semibold">{s(p, "client")}</p><p class="text-xs leading-[1.5] text-muted">{format!("Reference {number}")}</p></div>
                                <span class="text-xs font-medium tabular-nums">{fm::money(p["totalCents"].as_i64().unwrap_or(0), &s(p, "currency"), true)}</span>
                                <span class="tag-done font-medium">{format!("{} · {number}", if s(p, "via") == "WISE" { "Matched" } else { "Marked paid" })}</span>
                            </li>
                        }
                    }).collect_view()}
                </ul>
            })}
        {Sec::new("Payment matching").list()
            .meta(view! { <span class="tag-warning font-medium">{if auto { "Needs setup" } else { "Off" }}</span> })
            .desc(format!("Invoices sent with “Mark as paid when the payment arrives” are paid automatically when a Wise payment in the same currency has the invoice number in its reference. Part payments reduce the balance. Anything else waits under Wise payments to check.{}", if matched30 > 0 { format!(" {matched30} matched in the last 30 days.") } else { String::new() }))
            .render(view! {
                <dl class="flex flex-col">
                    {match_rows.into_iter().map(|(label, value, (cls, tag))| view! {
                        <div class=format!("{LIST_ROW} items-start")>
                            <div class="flex-1 min-w-0">
                                <dt class="text-sm leading-[1.5] font-semibold">{label}</dt>
                                <dd class="text-xs leading-[1.5] text-muted">{value}</dd>
                            </div>
                            <span class=format!("{cls} font-medium")>{tag}</span>
                        </div>
                    }).collect_view()}
                </dl>
                <div class="flex flex-wrap items-center gap-2 pt-1 pb-3">
                    <button type="button" class="btn-secondary btn-sm" disabled=!token on:click=not_connected>"Check now"</button>
                    <button type="button" class="btn-primary btn-sm" disabled=!token || webhook.is_none() on:click=not_connected
                        title=if !token { Some("Add the Wise API token first") } else if webhook.is_none() { Some("APP_URL must be the live https address") } else { None }>"Turn on payment matching"</button>
                </div>
                <details class="border-t border-line group" open=true>
                    <summary class="cursor-pointer text-sm leading-[1.5] font-semibold min-h-11 flex items-center">"How to set it up"</summary>
                    <ol class="list-decimal pl-5 flex flex-col gap-3 text-xs leading-[1.5] text-muted pb-2">
                        <li><span class="text-fg font-medium">"API token."</span>" In Wise, open Settings → Developer tools → API tokens, add a token and put it in Settings → Integrations & API keys. Omnexiar never moves money with it."</li>
                        <li><span class="text-fg font-medium">"Webhook."</span>" Press Turn on payment matching. If Wise doesn’t let the token do that, create it in Wise (Settings → Developer tools → Webhooks): event “Balance update” (balances#update), URL "
                            <code class="font-mono text-fg break-all">{webhook.clone().unwrap_or_else(|| "https://<your domain>/api/wise/webhook".into())}</code>"."
                            {webhook.is_none().then_some(" Set APP_URL to the live https address first — Wise only calls https on port 443.")}
                            " Omnexiar refuses any call that isn’t signed by Wise."</li>
                        <li><span class="text-fg font-medium">"Reference."</span>" Clients pay with the invoice number as the reference — invoice emails and PDFs already ask for it."</li>
                        <li><span class="text-fg font-medium">"Payer’s name."</span>" Wise’s webhook says how much arrived but not the reference. The reference is on the balance statement, and Wise no longer lets personal API tokens read statements for UK and EEA accounts. So Omnexiar reads who paid from your Wise activity and lists the payment under Wise payments to check, with the invoice from that client for that amount first. You press Assign; nothing is marked paid on a guess."</li>
                    </ol>
                </details>
            })}
        {Sec::new("How invoices use Wise").desc("Saved for every new and unpaid invoice.").render(view! {
            <div>
                <label class="label mb-1" for="wise-quickpay">"Wise Quick Pay link"</label>
                <input id="wise-quickpay" class="input" type="url" inputmode="url" maxlength="120" placeholder="https://wise.com/pay/business/yourname"
                    prop:value=move || st.with(|x| s(x, "quickPay")) on:input=move |e| { let v = event_target_value(&e); st.update(|x| x["quickPay"] = json!(v)); } aria-describedby="wise-quickpay-hint" />
                <p id="wise-quickpay-hint" class="text-xs leading-[1.5] text-muted mt-1">"In Wise: Account → Quick Pay → copy your link. Each invoice adds its amount, currency and number to it."</p>
            </div>
            <div class="flex flex-col">
                {PREFS.iter().map(|&(k, label, sub)| view! {
                    <div class=format!("{LIST_ROW} text-xs")>
                        <div class="flex-1"><p class="leading-[1.5]">{label}</p><p class="leading-[1.5] text-muted">{sub}</p></div>
                        <Toggle on=Signal::derive(move || st.with(|x| b(x, k))) label=label on_change=Callback::new(move |v: bool| st.update(|x| x[k] = json!(v))) />
                    </div>
                }).collect_view()}
            </div>
        })}
        {Sec::new("Contractor payouts").desc("Wise tells Omnexiar when a payout is funded, sent or cancelled.").render(view! {
            <div class="flex flex-wrap items-center gap-3">
                <p class="flex-1 min-w-[200px] text-sm leading-[1.5] text-muted"><span class="tag-new mr-2">"Off"</span>"Connect Wise first (Settings → Integrations & API keys). The webhook is then set up automatically."</p>
            </div>
        })}
        {Sec::new("Access & security").render(view! {
            {["Omnexiar sends money only when an owner or Finance pays a contractor invoice and confirms with their password", "Only owners see balances",
              "Wise webhooks are accepted only with Wise’s signature", "Every payment event is written to the audit log"].into_iter().map(|t| view! {
                <p class="flex gap-2 text-xs leading-[1.5]"><Svg html=icon(si::SHIELD_CHECK_FILL, "size-3.5 mt-0.5 text-delivered shrink-0") />{t}</p>
            }).collect_view()}
        })}
        {move || edit.get().map(|c| account_dialog(c, st, Callback::new(move |_| edit.set(None))))}
        {unsaved_bar(dirty, pending.into(), save, discard)}
    }.into_any()
}

fn account_dialog(cur: &'static str, st: RwSignal<Value>, close: Callback<()>) -> AnyView {
    let keys: [(&str, &str); 2] = match cur { "GBP" => [("sortCode", "Sort code"), ("account", "Account number")], "EUR" => [("iban", "IBAN"), ("bic", "BIC / SWIFT")], _ => [("routing", "Routing number"), ("account", "Account number")] };
    let acct = st.with_untracked(|x| x["accounts"][cur].clone());
    let name = RwSignal::new(st.with_untracked(|x| s(x, "accountName")));
    let vals = RwSignal::new(json!({ keys[0].0: s(&acct, keys[0].0), keys[1].0: s(&acct, keys[1].0), "usedFor": s(&acct, "usedFor") }));
    let input = move |id: String, k: &'static str, max: &'static str| view! {
        <input id=id class="input" maxlength=max prop:value=move || vals.with(|v| s(v, k)) on:input=move |e| { let x = event_target_value(&e); vals.update(|v| v[k] = json!(x)); } />
    };
    let submit = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        let v = vals.get_untracked();
        let n = name.get_untracked().trim().to_string();
        st.update(|x| {
            for k in [keys[0].0, keys[1].0, "usedFor"] { x["accounts"][cur][k] = v[k].clone(); }
            if !n.is_empty() { x["accountName"] = json!(n); }
        });
        close.run(());
    };
    view! {
        <Modal title=format!("{cur} account details") description="Printed on invoices and the client portal for clients billed in this currency.".to_string() size="520" close=close>
            <form class="flex flex-col gap-3" on:submit=submit>
                <div><label class="label" for="ad-name">"Account name"</label>
                    <input id="ad-name" class="input" maxlength="80" prop:value=move || name.get() on:input=move |e| name.set(event_target_value(&e)) /></div>
                {keys.into_iter().map(|(k, label)| view! { <div><label class="label" for=format!("ad-{k}")>{label}</label>{input(format!("ad-{k}"), k, "40")}</div> }).collect_view()}
                <div><label class="label" for="ad-used">"Used for"</label>{input("ad-used".into(), "usedFor", "80")}</div>
                <div class="flex flex-wrap justify-end gap-2 pt-1"><button type="button" class="btn-tonal btn-sm" on:click=move |_| close.run(())>"Cancel"</button><button type="submit" class="btn-primary btn-sm">"Done"</button></div>
            </form>
        </Modal>
    }.into_any()
}
