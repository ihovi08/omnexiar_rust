//! Contracts, part 2b: Bulk send (src/app/(app)/contracts/bulk/page.tsx, components/contracts/BulkSendClient.tsx).
//! Figma: Contracts — Bulk send 2074:5188. Steps: template → recipients (CSV / paste / typed, per-row checks) → review & send.
//! Owners only. Not here: the phone step-by-step layout (phones get the same cards stacked).
use super::*;
use crate::contract_text::{self as ct, RecipientRow};
use wasm_bindgen::closure::Closure;

const MAX_ROWS: usize = 100;
const COLLAPSED: usize = 6;
const CELL: &str = "w-full min-w-0 h-11 bg-transparent rounded px-1 -mx-1 text-xs text-fg outline-none hover:bg-surface-2/60 focus:bg-surface-2 focus:ring-2 focus:ring-focus/40";
const ROTATE_CCW: &str = r#"<path d="M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"/><path d="M3 3v5h5"/>"#;

fn plural(n: usize, one: &str, many: &str) -> String { format!("{n} {}", if n == 1 { one } else { many }) }

/// RecoveryMessage: icon · title + detail · actions.
fn recovery(tone: &'static str, title: String, detail: Option<String>, actions: Option<AnyView>) -> impl IntoView {
    let color = match tone { "error" => "text-delayed", "warning" => "text-warning", _ => "text-brand-text" };
    view! {
        <div role=if tone == "error" { "alert" } else { "status" } class="flex items-center gap-3 rounded-lg px-3.5 py-3 bg-surface-2">
            <Svg html=lucide(ui::lucide::CIRCLE_X, &format!("size-[18px] shrink-0 {color}")) />
            <div class="flex-1 min-w-0 leading-[1.5]">
                <p class="text-sm font-semibold text-fg">{title}</p>
                {detail.map(|d| view! { <div class="text-xs text-muted mt-0.5">{d}</div> })}
            </div>
            {actions.map(|a| view! { <div class="flex items-center gap-3 shrink-0">{a}</div> })}
        </div>
    }
}

#[component]
pub fn BulkSendPage() -> impl IntoView {
    let data = RwSignal::new(None::<Value>);
    let t = ui::toasts();
    spawn_local(async move {
        match api::get::<Value>("/api/contract-bulk").await {
            Ok(v) => { data.try_set(Some(v)); }
            Err(e) => if !e.signed_out() { t.error(e.error) },
        }
    });
    let initial = use_query_map().with_untracked(|q| q.get("template"));
    view! {
        // While loading: a placeholder in the shape of what comes.
        {move || data.get().is_none().then(|| view! { <crate::ui::SkelPage kind="list" /> })}
        {move || data.get().map(|d| if b(&d, "noAccess") {
            view! {
                <div class="page space-y-8">
                    <h1 class="h1">"Bulk send"</h1>
                    <div class="card px-6 pt-9 pb-6 flex flex-col items-center gap-2.5 text-center">
                        <Svg html=lucide(ui::lucide::LOCK, "size-7 text-subtle") />
                        <p class="text-base font-semibold leading-[1.4] text-fg">"You don’t have access to Bulk send"</p>
                        <p class="text-xs leading-[1.5] text-muted max-w-md">"Only owners can send contracts. Ask an owner if something needs signing."</p>
                        <A href="/contracts" attr:class="btn-secondary btn-sm">"Back to contracts"</A>
                    </div>
                </div>
            }.into_any()
        } else { bulk_view(d, initial.clone()).into_any() })}
    }
}

fn step(n: u8, state: impl Fn() -> &'static str + Copy + Send + Sync + 'static, title: &'static str, sub: impl Fn() -> Option<String> + Send + Sync + 'static) -> impl IntoView {
    view! {
        <li class="flex items-center gap-2.5" aria-current=move || (state() == "active").then_some("step")>
            <span class=move || if state() == "todo" { "size-7 rounded-full grid place-items-center text-xs font-medium bg-surface-2 text-muted" } else { "size-7 rounded-full grid place-items-center text-xs font-medium bg-brand text-white" }>
                {move || if state() == "done" { view! { <span aria-label="Done"><Svg html=ui::lucide_w(ui::lucide::CHECK, "size-3.5", 3.0) /></span> }.into_any() } else { n.to_string().into_any() }}
            </span>
            <span class="text-xs">
                <span class=move || if state() == "todo" { "block leading-[1.3] font-medium text-muted" } else { "block leading-[1.3] font-medium text-fg" }>{title}</span>
                {move || sub().map(|s| view! { <span class="block leading-[1.5] text-muted">{s}</span> })}
            </span>
        </li>
    }
}

fn level(title: &'static str, note: &'static str, desc: &'static str, selected: bool) -> impl IntoView {
    view! {
        <div aria-disabled=(!selected).then_some("true") class=if selected { "rounded-lg border p-3.5 flex gap-3 items-start border-selected bg-brand-subtle" } else { "rounded-lg border p-3.5 flex gap-3 items-start border-line bg-surface-2 opacity-70" }>
            <span aria-hidden="true" class=if selected { "mt-0.5 size-4 rounded-full border-2 shrink-0 border-focus bg-brand shadow-[inset_0_0_0_3px_var(--color-brand-subtle)]" } else { "mt-0.5 size-4 rounded-full border-2 shrink-0 border-muted" } />
            <div class="flex-1 min-w-0 leading-[1.5]">
                <p class="flex items-center gap-2"><span class="flex-1 text-sm font-semibold">{title}</span><span class="text-xs text-muted whitespace-nowrap">{note}</span></p>
                <p class="text-xs text-muted mt-1">{desc}</p>
            </div>
        </div>
    }
}

fn kv(k: &'static str, v: AnyView) -> impl IntoView {
    view! { <div class="flex gap-2 text-xs leading-[1.5]"><span class="w-[110px] shrink-0 text-muted">{k}</span><div class="flex-1 min-w-0 text-fg">{v}</div></div> }
}

fn who(r: &RecipientRow, fallback: String) -> String {
    if !r.email.is_empty() { r.email.clone() } else if !r.name.is_empty() { r.name.clone() } else { fallback }
}

fn bulk_view(d: Value, initial: Option<String>) -> impl IntoView {
    let t = ui::toasts();
    let templates = arr(&d, "templates");
    let me_name = s(&d["me"], "name");
    let me_email = s(&d["me"], "email").to_lowercase();
    let company = s(&d, "companyName");
    let today = s(&d, "today");
    let tid = RwSignal::new(initial.filter(|i| templates.iter().any(|x| s(x, "id") == *i)));
    let tpl = { let ts = templates.clone(); Memo::new(move |_| tid.get().and_then(|id| ts.iter().find(|x| s(x, "id") == id).cloned())) };
    let vars = Memo::new(move |_| tpl.get().map(|x| arr(&x, "variables").iter().filter_map(|v| v.as_str().map(String::from)).collect::<Vec<_>>()).unwrap_or_default());
    let rows = RwSignal::new(Vec::<RecipientRow>::new());
    let source = RwSignal::new(None::<String>);
    let missing = RwSignal::new(Vec::<String>::new());
    let paste = RwSignal::new(String::new());
    let expanded = RwSignal::new(false);
    let countersign = RwSignal::new(true);
    let preview = RwSignal::new(None::<usize>);
    let result = RwSignal::new(None::<Value>);
    let error = RwSignal::new(None::<String>);
    let pending = RwSignal::new(false);
    let review = RwSignal::new(false);

    let checks = {
        let me = me_email.clone();
        Memo::new(move |_| {
            let v = vars.get();
            let on = countersign.get();
            rows.with(|rs| {
                let mut c = ct::check_rows(rs, &v);
                if on { for (i, r) in rs.iter().enumerate() { if r.email.trim().to_lowercase() == me { c[i] = Some("You countersign".into()); } } }
                c
            })
        })
    };
    let ready = Memo::new(move |_| checks.with(|c| c.iter().filter(|x| x.is_none()).count()));
    let bad = Memo::new(move |_| checks.with(|c| c.iter().enumerate().filter_map(|(i, e)| e.clone().map(|e| (i, e))).collect::<Vec<_>>()));
    let len = Memo::new(move |_| rows.with(|r| r.len()));
    let shown = Memo::new(move |_| { let n = len.get(); if expanded.get() || n <= COLLAPSED + 2 { n } else { COLLAPSED } });

    let load = move |text: String, name: String| {
        if tpl.get_untracked().is_none() { return; }
        let parsed = ct::parse_csv(&text, MAX_ROWS + 2);
        let (mut rs, miss) = ct::rows_from_csv(&parsed, &vars.get_untracked());
        missing.set(miss);
        if parsed.len().saturating_sub(1) > MAX_ROWS { t.error(format!("Only the first {MAX_ROWS} rows were loaded. Send the rest in another batch.")); }
        rs.truncate(MAX_ROWS);
        rows.set(rs);
        source.set(Some(name));
        result.set(None);
        error.set(None);
        expanded.set(false);
    };
    let file = NodeRef::<leptos::html::Input>::new();
    let on_file = move |_| {
        let Some(input) = file.get_untracked() else { return };
        let input: JsValue = input.into();
        let f = js_sys::Reflect::get_u32(&js_get(&input, "files"), 0).unwrap_or(JsValue::UNDEFINED);
        let _ = js_sys::Reflect::set(&input, &JsValue::from_str("value"), &JsValue::from_str(""));
        if f.is_undefined() || f.is_null() { return; }
        if js_get(&f, "size").as_f64().unwrap_or(0.0) > 1_000_000.0 { t.error("That file is over 1 MB. Bulk send takes up to 100 rows."); return; }
        let name = js_get(&f, "name").as_string().unwrap_or_default();
        let Ok(text_fn) = js_get(&f, "text").dyn_into::<js_sys::Function>() else { return };
        let Ok(promise) = text_fn.call0(&f).and_then(|p| p.dyn_into::<js_sys::Promise>()) else { return };
        let done = Closure::once_into_js(move |text: JsValue| load(text.as_string().unwrap_or_default(), name));
        if let Ok(then) = js_get(&promise, "then").dyn_into::<js_sys::Function>() { let _ = then.call1(&promise, &done); }
    };
    let sample = move || -> String {
        let v = vars.get();
        let mut head = vec!["name".to_string(), "email".to_string()];
        head.extend(v.iter().cloned());
        let mut ex = vec!["Ana Kovač".to_string(), "ana@example.com".to_string()];
        ex.extend(v.iter().map(|x| if x.contains("date") { "1 Dec 2026".to_string() } else if x.contains("rate") || x.contains("price") { "£420".to_string() } else { format!("{x} value") }));
        let q = |c: &String| if c.contains('"') || c.contains(',') { format!("\"{}\"", c.replace('"', "\"\"")) } else { c.clone() };
        format!("{}\n{}\n", head.join(","), ex.iter().map(q).collect::<Vec<_>>().join(","))
    };
    let add_row = move |_| {
        let v = vars.get_untracked();
        rows.update(|rs| rs.push(RecipientRow { name: String::new(), email: String::new(), values: v.iter().map(|x| (x.clone(), String::new())).collect() }));
        if source.get_untracked().is_none() { source.set(Some("Typed in".into())); }
        expanded.set(true);
    };

    let send = move |subset: Option<Vec<RecipientRow>>| {
        let Some(x) = tpl.get_untracked() else { return };
        if pending.get_untracked() { return; }
        let is_subset = subset.is_some();
        let c = checks.get_untracked();
        let to_send: Vec<RecipientRow> = subset.unwrap_or_else(|| rows.with_untracked(|rs| rs.iter().zip(&c).filter(|(_, c)| c.is_none()).map(|(r, _)| r.clone()).collect()));
        if to_send.is_empty() { return; }
        let local: Vec<Value> = if is_subset { vec![] } else {
            rows.with_untracked(|rs| rs.iter().zip(&c).filter_map(|(r, c)| c.as_ref().map(|e| json!({ "email": who(r, "row".into()), "reason": e }))).collect())
        };
        pending.set(true);
        error.set(None);
        let body = json!({ "templateId": s(&x, "id"), "countersign": countersign.get_untracked(), "rows": to_send });
        spawn_local(async move {
            match api::post::<Value, _>("/api/contract-bulk", &body).await {
                Ok(r) if r["error"].is_string() => { error.try_set(Some(s(&r, "error"))); }
                Ok(r) => {
                    let merged = match (is_subset, result.get_untracked()) {
                        (true, Some(p)) => { let mut sent = arr(&p, "sent"); sent.extend(arr(&r, "sent")); json!({ "sent": sent, "skipped": p["skipped"], "failed": r["failed"] }) }
                        _ => { let mut sk = local; sk.extend(arr(&r, "skipped")); json!({ "sent": r["sent"], "skipped": sk, "failed": r["failed"] }) }
                    };
                    result.try_set(Some(merged));
                }
                Err(e) => if !e.signed_out() { error.try_set(Some(e.error)); },
            }
            pending.try_set(false);
        });
    };

    let has_t = move || tpl.with(|x| x.is_some());
    let has_result = move || result.with(|r| r.is_some());
    let s1 = move || if has_t() { "done" } else { "active" };
    let s2 = move || if has_result() { "done" } else if has_t() { "active" } else { "todo" };
    let s3 = move || if has_result() { "done" } else if review.get() { "active" } else { "todo" };
    let send_label = move || if pending.get() { "Sending…".to_string() } else { format!("Send {}", plural(ready.get(), "contract", "contracts")) };

    // ── Main column ──
    let choose = {
        let templates = templates.clone();
        move || view! {
            <section class="card p-6 flex flex-col gap-4" aria-label="Choose a template">
                <div><h2 class="text-base leading-[1.4] font-semibold">"Choose a template"</h2><p class="text-xs leading-[1.5] text-muted">"Only published templates can be bulk sent."</p></div>
                {templates.iter().map(|x| {
                    let id = s(x, "id");
                    let nv = arr(x, "variables").len();
                    view! {
                        <button class="rounded-lg border border-hover bg-surface-2 hover:border-focus px-3.5 py-3 flex items-center gap-2 text-left" on:click=move |_| tid.set(Some(id.clone()))>
                            <Svg html=lucide(lc::FILE_CHECK, "size-3.5 text-muted") />
                            <span class="flex-1 text-sm font-semibold">{s(x, "name")}</span>
                            <span class="text-xs text-muted">{format!("v{} · {}", n(x, "version"), plural(nv, "value", "values"))}</span>
                        </button>
                    }
                }).collect_view()}
                {templates.is_empty().then(|| view! {
                    <p class="text-sm text-muted">"No published templates yet. "<A href="/contracts/templates" attr:class="text-brand-soft underline">"Create one"</A>", then ask an owner to publish it."</p>
                })}
            </section>
        }
    };

    let row_view = move |i: usize| {
        let err = move || checks.with(|c| c.get(i).cloned().flatten());
        let vs = vars.get_untracked();
        view! {
            <tr class=move || if err().is_some() { "group bg-delayed-bg" } else { "group" }>
                <td class="px-2 py-[5px] rounded-l">
                    <input aria-label=format!("Row {} name", i + 1) maxlength="300" class=CELL
                        prop:value=move || rows.with(|r| r.get(i).map(|x| x.name.clone()).unwrap_or_default())
                        on:input=move |e| { let v = event_target_value(&e); rows.update(|r| if let Some(x) = r.get_mut(i) { x.name = v }) } />
                </td>
                <td class="px-2 py-[5px]">
                    <input aria-label=format!("Row {} email", i + 1) maxlength="300"
                        class=move || format!("{CELL} {}", if err().is_some_and(|e| e.to_lowercase().contains("email")) { "text-delayed" } else { "text-muted" })
                        prop:value=move || rows.with(|r| r.get(i).map(|x| x.email.clone()).unwrap_or_default())
                        on:input=move |e| { let v = event_target_value(&e); rows.update(|r| if let Some(x) = r.get_mut(i) { x.email = v }) } />
                </td>
                {vs.into_iter().map(|var| {
                    let (k1, k2) = (var.clone(), var.clone());
                    view! {
                        <td class="px-2 py-[5px]">
                            <input aria-label=format!("Row {} {var}", i + 1) maxlength="300" class=format!("{CELL} font-medium")
                                prop:value=move || rows.with(|r| r.get(i).and_then(|x| x.values.get(&k1).cloned()).unwrap_or_default())
                                on:input=move |e| { let v = event_target_value(&e); let k = k2.clone(); rows.update(|r| if let Some(x) = r.get_mut(i) { x.values.insert(k, v); }) } />
                        </td>
                    }
                }).collect_view()}
                <td class="px-2 py-[5px] rounded-r">
                    <span class="flex items-center gap-1.5">
                        {move || match err() {
                            None => view! { <Svg html=lucide(ui::lucide::CIRCLE_CHECK, "size-3.5 text-delivered") /><span class="flex-1 whitespace-nowrap text-delivered">"Ready"</span> }.into_any(),
                            Some(e) => view! { <Svg html=lucide(ui::lucide::CIRCLE_X, "size-3.5 text-delayed") /><span class="flex-1 whitespace-nowrap text-delayed">{e}</span> }.into_any(),
                        }}
                        <button class="size-11 grid place-items-center rounded-full text-muted hover:text-fg hover:bg-surface-2" aria-label=format!("Preview contract for row {}", i + 1)
                            on:click=move |_| preview.set(Some(i))><Svg html=lucide(lc::EYE, "size-3.5") /></button>
                        <button class="size-11 grid place-items-center rounded-full text-muted hover:text-delayed hover:bg-surface-2" aria-label=format!("Remove row {}", i + 1)
                            on:click=move |_| rows.update(|r| { if i < r.len() { r.remove(i); } })><Svg html=lucide(ui::lucide::X, "size-3.5") /></button>
                    </span>
                </td>
            </tr>
        }
    };

    let recipients = move || {
        let vs = vars.get_untracked();
        let tname = tpl.get_untracked().map(|x| s(&x, "name")).unwrap_or_default();
        let head_vs = vs.clone();
        view! {
            <section class="card p-6 flex flex-col gap-4" aria-label="Recipients">
                <div class="flex flex-wrap items-center gap-2">
                    <div class="flex-1 min-w-0">
                        <h2 class="text-base leading-[1.4] font-semibold">"Recipients"</h2>
                        <p class="text-xs leading-[1.5] text-muted">{move || {
                            let n = len.get();
                            if n == 0 { return format!("Columns: name, email{}", vars.get().iter().map(|v| format!(", {v}")).collect::<String>()); }
                            let nb = bad.with(|b| b.len());
                            format!("{} · {} · {}", source.get().unwrap_or_default(), plural(n, "row", "rows"),
                                if nb > 0 { format!("{nb} need{} fixing", if nb == 1 { "s" } else { "" }) } else { "all ready".into() })
                        }}</p>
                    </div>
                    <input node_ref=file type="file" accept=".csv,.tsv,.txt,text/csv,text/tab-separated-values,text/plain" class="sr-only" aria-label="CSV file" on:change=on_file />
                    <button class="btn-secondary btn-sm" on:click=move |_| { if let Some(f) = file.get_untracked() { f.click(); } }>{move || if len.get() > 0 { "Replace CSV" } else { "Upload CSV" }}</button>
                    <button class="h-control px-4 rounded-full text-xs font-medium text-brand-soft hover:bg-surface-2" on:click=add_row>"Add row"</button>
                    <button class="h-control px-3 rounded-full text-xs font-medium text-muted hover:text-fg"
                        on:click=move |_| { tid.set(None); rows.set(vec![]); source.set(None); missing.set(vec![]); }>"Change template"</button>
                </div>
                {move || missing.with(|m| (!m.is_empty()).then(|| {
                    let list = m.iter().map(|x| if x == "name" || x == "email" { x.clone() } else { format!("{{{{{x}}}}}") }).collect::<Vec<_>>().join(", ");
                    recovery("warning", "Some columns are missing".into(), Some(format!("Add {list} to the CSV header, then upload it again.")), None)
                }))}
                {move || if len.get() == 0 {
                    let tn = tname.clone();
                    view! {
                        <div class="space-y-3">
                            <textarea class="input text-xs leading-[1.6] font-mono min-h-[160px]" rows="7" aria-label="Paste recipients"
                                placeholder=move || format!("Paste rows from a spreadsheet, header first:\n{}", sample())
                                prop:value=move || paste.get() on:input=move |e| paste.set(event_target_value(&e))></textarea>
                            <div class="flex flex-wrap items-center gap-3">
                                <button class="btn-secondary btn-sm" disabled=move || paste.with(|p| p.trim().is_empty()) on:click=move |_| load(paste.get_untracked(), "Pasted list".into())>"Check rows"</button>
                                <a class="text-xs font-medium text-brand-soft hover:underline"
                                    download=format!("{}-recipients.csv", tn.chars().map(|c| if c.is_alphanumeric() || c == '_' || c == '-' { c } else { '-' }).collect::<String>().to_lowercase())
                                    href=move || format!("data:text/csv;charset=utf-8,{}", enc(&sample()))>"Download a sample CSV"</a>
                                <span class="text-xs text-muted">{format!("Up to {MAX_ROWS} rows per batch.")}</span>
                            </div>
                        </div>
                    }.into_any()
                } else {
                    let hv = head_vs.clone();
                    let min_w = 520 + hv.len() * 110;
                    view! {
                        <div class="overflow-x-auto -mx-2 px-2">
                            <table class="w-full table-fixed text-xs" style=format!("min-width:{min_w}px")>
                                <thead>
                                    <tr class="border-b border-line">
                                        <th class="text-xs leading-[1.3] font-semibold text-muted text-left p-2 pb-4 w-[132px]">"Name"</th>
                                        <th class="text-xs leading-[1.3] font-semibold text-muted text-left p-2 pb-4 w-[242px]">"Email"</th>
                                        {hv.iter().map(|v| view! { <th class="text-left p-2 pb-4 w-[112px] font-normal"><span class="rounded bg-brand-subtle px-1.5 py-px font-medium leading-[1.3] text-brand-soft whitespace-nowrap">{format!("{{{{{v}}}}}")}</span></th> }).collect_view()}
                                        <th class="text-xs leading-[1.3] font-semibold text-muted text-left p-2 pb-4">"Check"</th>
                                    </tr>
                                </thead>
                                <tbody>
                                    <tr aria-hidden="true"><td class="h-2"></td></tr>
                                    {move || (0..shown.get()).map(row_view).collect_view()}
                                </tbody>
                            </table>
                            {move || (shown.get() < len.get()).then(|| {
                                let hidden = len.get() - shown.get();
                                let hb = bad.with(|b| b.iter().filter(|(i, _)| *i >= shown.get()).count());
                                view! {
                                    <button class="mt-3 text-xs text-muted hover:text-fg" on:click=move |_| expanded.set(true)>
                                        {format!("+ {hidden} more rows, {}", if hb > 0 { format!("{hb} need{} fixing", if hb == 1 { "s" } else { "" }) } else { "all ready".into() })}
                                    </button>
                                }
                            })}
                        </div>
                    }.into_any()
                }}
            </section>
        }
    };

    let review_view = {
        let me_name = me_name.clone();
        move || {
            let x = tpl.get_untracked().unwrap_or_default();
            let then = if countersign.get_untracked() { format!(", then {me_name} countersigns") } else { String::new() };
            view! {
                <section class="card p-6 flex flex-col gap-4" aria-label="Review and send">
                    <div>
                        <h2 class="text-base leading-[1.4] font-semibold">"Review before sending"</h2>
                        <p class="text-xs leading-[1.5] text-muted">{format!("Nothing has been sent yet. Each person below gets their own “{}” v{} to sign by email{then}.", s(&x, "name"), n(&x, "version"))}</p>
                    </div>
                    {move || bad.with(|b| (!b.is_empty()).then(|| {
                        let detail = rows.with(|rs| b.iter().take(4).map(|(i, e)| {
                            let r = &rs[*i];
                            format!("{}: {e}", if !r.name.is_empty() { r.name.clone() } else if !r.email.is_empty() { r.email.clone() } else { "Row".into() })
                        }).collect::<Vec<_>>().join(" · "));
                        recovery("warning", format!("{} will be skipped", plural(b.len(), "row", "rows")), Some(detail), None)
                    }))}
                    <ul class="divide-y divide-line" aria-label="Contracts to send">
                        {move || {
                            let c = checks.get();
                            rows.with(|rs| rs.iter().enumerate().filter(|(i, _)| c[*i].is_none()).map(|(i, r)| view! {
                                <li class="flex items-center gap-3 min-h-11 text-xs">
                                    <Svg html=lucide(ui::lucide::CIRCLE_CHECK, "size-3.5 text-delivered shrink-0") />
                                    <span class="w-[160px] truncate text-fg">{r.name.clone()}</span>
                                    <span class="flex-1 truncate text-muted">{r.email.clone()}</span>
                                    <button class="h-control px-3 rounded-full font-medium text-brand-soft hover:bg-surface-2" on:click=move |_| preview.set(Some(i))>"Preview"</button>
                                </li>
                            }).collect_view())
                        }}
                    </ul>
                    <div class="flex items-center gap-3">
                        <button class="btn-secondary btn-sm" disabled=move || pending.get() on:click=move |_| review.set(false)>"Back to recipients"</button>
                        <button class="btn-primary btn-sm" disabled=move || ready.get() == 0 || pending.get() on:click=move |_| send(None)>{send_label}</button>
                    </div>
                </section>
            }
        }
    };

    let results = move || {
        let r = result.get().unwrap_or_default();
        let (sent, skipped, failed) = (arr(&r, "sent"), arr(&r, "skipped"), arr(&r, "failed"));
        let retry: Vec<String> = failed.iter().map(|f| s(f, "email")).collect();
        view! {
            <section class="card p-6 flex flex-col gap-4" aria-label="Send results">
                <div>
                    <h2 class="text-base leading-[1.4] font-semibold">{format!("{} sent", plural(sent.len(), "contract", "contracts"))}</h2>
                    <p class="text-xs leading-[1.5] text-muted">"Each recipient got their own signing link. Track them on Contracts."</p>
                </div>
                {(!failed.is_empty()).then(|| recovery("error", format!("{} didn’t send", plural(failed.len(), "contract", "contracts")),
                    Some(failed.iter().take(3).map(|f| format!("{}: {}", s(f, "email"), s(f, "reason"))).collect::<Vec<_>>().join(" · ")),
                    Some(view! {
                        <button class="btn-secondary btn-sm" disabled=move || pending.get()
                            on:click=move |_| send(Some(rows.with_untracked(|rs| rs.iter().filter(|r| retry.contains(&r.email.trim().to_lowercase())).cloned().collect())))>
                            <Svg html=lucide(ROTATE_CCW, "size-3.5") />"Try again"
                        </button>
                    }.into_any())))}
                {(!skipped.is_empty()).then(|| recovery("warning", format!("{} skipped", if skipped.len() == 1 { "1 row was".to_string() } else { format!("{} rows were", skipped.len()) }),
                    Some(skipped.iter().take(4).map(|f| format!("{}: {}", s(f, "email"), s(f, "reason"))).collect::<Vec<_>>().join(" · ")), None))}
                <ul class="divide-y divide-line">
                    {sent.iter().map(|x| view! {
                        <li class="flex items-center gap-2 py-2.5 text-xs">
                            <Svg html=lucide(ui::lucide::CIRCLE_CHECK, "size-3.5 text-delivered") />
                            <span class="flex-1">{s(x, "email")}</span>
                            <A href=format!("/contracts/{}", s(x, "id")) attr:class="font-medium text-brand-soft hover:underline">"Open"</A>
                        </li>
                    }).collect_view()}
                </ul>
            </section>
        }
    };

    let main = move || {
        if !has_t() { choose().into_any() }
        else if has_result() { results().into_any() }
        else if review.get() { review_view().into_any() }
        else { recipients().into_any() }
    };

    let (me2, company2) = (me_name.clone(), company.clone());
    let preview_modal = move || {
        let i = preview.get()?;
        let x = tpl.get()?;
        let r = rows.with_untracked(|rs| rs.get(i).cloned())?;
        let mut values: Vec<(String, String)> = r.values.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        values.extend([("signer.name".into(), r.name.clone()), ("signer.email".into(), r.email.clone()), ("today".into(), today.clone()), ("company.name".into(), company.clone())]);
        let text = ct::fill_variables(&s(&x, "body"), &values);
        let blocks = ct::blocks_json(&text).as_array().cloned().unwrap_or_default();
        let title = format!("Preview — {}", if r.name.is_empty() { format!("row {}", i + 1) } else { r.name.clone() });
        Some(view! {
            <Modal title=title size="lg" close=Callback::new(move |_| preview.set(None))>
                <div class="max-h-[60vh] overflow-y-auto rounded-lg bg-surface-2 p-6">{document_body(blocks)}</div>
                <p class="text-xs text-muted mt-3">"Placeholders still shown as {{…}} are missing a value for this row."</p>
            </Modal>
        })
    };

    view! {
        <div class="page space-y-8">
            <div class="flex flex-wrap items-end gap-4">
                <div class="mr-auto min-w-0">
                    <h1 class="h1">"Bulk send"</h1>
                    <p class="text-sm leading-[1.5] text-muted mt-1 max-w-[582px]">"Send one template to many people at once. Each person gets their own contract, values and audit trail."</p>
                </div>
                <div class="flex items-center gap-3">
                    <A href="/contracts/templates" attr:class="h-control px-4 grid place-items-center rounded-full text-xs font-medium text-brand-soft hover:bg-surface-2">{move || if has_result() { "Done" } else { "Cancel" }}</A>
                    {move || (!has_result() && !review.get()).then(|| view! {
                        <button class="btn-primary btn-sm" disabled=move || !has_t() || ready.get() == 0 || missing.with(|m| !m.is_empty()) on:click=move |_| review.set(true)>
                            {move || format!("Review {}", plural(ready.get(), "contract", "contracts"))}
                        </button>
                    })}
                    {move || (!has_result() && review.get()).then(|| view! {
                        <button class="btn-primary btn-sm" disabled=move || ready.get() == 0 || pending.get() on:click=move |_| send(None)>{send_label}</button>
                    })}
                </div>
            </div>

            <ol class="flex flex-wrap items-center gap-3" aria-label="Steps">
                {step(1, s1, "Template", move || Some(tpl.get().map(|x| format!("{} v{}", s(&x, "name"), n(&x, "version"))).unwrap_or("Choose one".into())))}
                <li aria-hidden="true" class=move || if has_t() { "h-0.5 w-12 bg-brand" } else { "h-0.5 w-12 bg-line" }></li>
                {step(2, s2, "Recipients", move || {
                    let n = len.get();
                    (n > 0).then(|| format!("{}{}", plural(n, "row", "rows"), if source.get().is_some_and(|s| s != "Typed in") { " from CSV" } else { "" }))
                })}
                <li aria-hidden="true" class=move || if has_result() || review.get() { "h-0.5 w-12 bg-brand" } else { "h-0.5 w-12 bg-line" }></li>
                {step(3, s3, "Review & send", || None)}
            </ol>

            <div class="flex flex-col lg:flex-row gap-4 items-start">
                <div class="flex-1 min-w-0 w-full space-y-4">
                    {move || error.get().map(|e| recovery("error", "Contracts weren’t sent".into(), Some(e),
                        Some(view! { <button class="btn-secondary btn-sm" on:click=move |_| send(None)>"Try again"</button> }.into_any())))}
                    {main}
                </div>
                <aside class="w-full lg:w-[400px] shrink-0 space-y-4">
                    <section class="card p-6 flex flex-col gap-4" aria-label="Signature level">
                        <div><h2 class="text-base leading-[1.4] font-semibold">"How signers prove who they are"</h2><p class="text-xs leading-[1.5] text-muted">"How strongly each signer’s identity is checked"</p></div>
                        {level("Email code", "Included", "Simple electronic signature (SES). Email one-time code · sealed PDF + audit trail", true)}
                        {level("ID check", "Not available yet", "Advanced electronic signature (AES). ID document + selfie check before signing · uniquely linked to the signer", false)}
                        {level("Qualified (EU legal standard)", "Not available yet", "eIDAS qualified certificate from a trust service provider · EU courts treat it like a handwritten signature", false)}
                    </section>
                    <section class="card p-6 flex flex-col gap-4" aria-label="Send settings">
                        <h2 class="text-base leading-[1.4] font-semibold">"Send settings"</h2>
                        {kv("Signing order", {
                            let me = me2.clone();
                            view! {
                                <label class="flex items-start gap-2 cursor-pointer">
                                    <input type="checkbox" class="accent-brand mt-0.5" prop:checked=move || countersign.get() disabled=has_result
                                        on:change=move |e| countersign.set(event_target_checked(&e)) />
                                    <span>{move || if countersign.get() { format!("Recipient → {me}") } else { "Recipient only".into() }}</span>
                                </label>
                            }.into_any()
                        })}
                        {kv("Reminders", "Manual, from each contract (every 6 hours at most)".into_any())}
                        {kv("Expires", "Never — void a contract any time".into_any())}
                        {kv("On completion", "Sealed PDF + audit trail for every signer".into_any())}
                        {kv("From", format!("{me_name} · {company2}").into_any())}
                        {move || (!has_result() && bad.with(|b| !b.is_empty())).then(|| {
                            let (i, e) = bad.with(|b| b[0].clone());
                            let nb = bad.with(|b| b.len());
                            let name = rows.with(|rs| rs.get(i).map(|r| r.name.clone()).filter(|n| !n.is_empty()).unwrap_or(format!("row {}", i + 1)));
                            let what = if e.to_lowercase().contains("email") { "email" } else { "row" };
                            let more = if nb > 1 { format!(" and {} more", nb - 1) } else { String::new() };
                            let r = ready.get();
                            view! {
                                <div class="rounded-lg bg-warning-bg px-3 py-2.5 flex items-center gap-2" role="status">
                                    <Svg html=lucide(ui::lucide::CIRCLE_X, "size-3.5 text-warning shrink-0") />
                                    <p class="text-xs leading-[1.5]">{format!("Fix {name}’s {what}{more} or {} be skipped. {} ready.", if nb > 1 { "they’ll" } else { "it’ll" },
                                        if r == 1 { "1 contract is".to_string() } else { format!("{r} contracts are") })}</p>
                                </div>
                            }
                        })}
                    </section>
                </aside>
            </div>
            {preview_modal}
        </div>
    }
}
