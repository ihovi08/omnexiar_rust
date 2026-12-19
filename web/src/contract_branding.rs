//! Contract branding uploads (components/contracts/BrandingCard.tsx file rows, BrandingDefaults.tsx).
//! Logo (PNG) and page template / letterhead (PDF). Files go to /api/contracts/branding, where they are checked and
//! rebuilt; the page only ever holds signed references. SVG logos and Word page templates aren't accepted.
//! Figma: New contract 2029:1795 and Contract templates — Editing 2160:9786 → Branding; Settings → Invoicing & VAT.
use super::*;

const LOGO_MAX: f64 = 1024.0 * 1024.0;
const LETTER_MAX: f64 = 5.0 * 1024.0 * 1024.0;

fn enc(s: &str) -> String { String::from(js_sys::encode_uri_component(s)) }
fn file_href(r: &str) -> String { format!("/api/contracts/branding/file?ref={}", enc(r)) }

/// brandingPreviewHref(): the sample contract with these files.
pub(crate) fn preview_href(v: &Value) -> String {
    let mut q = vec![];
    if let Some(r) = v["logo"]["ref"].as_str() { q.push(format!("logo={}", enc(r))); }
    if let Some(r) = v["letterhead"]["ref"].as_str() { q.push(format!("letterhead={}", enc(r))); }
    format!("/api/contracts/branding/preview?{}", q.join("&"))
}

/// What the server takes back: { logo: ref | null, letterhead: ref | null }.
pub(crate) fn refs(v: &Value) -> Value { json!({ "logo": v["logo"]["ref"], "letterhead": v["letterhead"]["ref"] }) }

/// New contract → Branding: the logo and page template follow the picked trading name unless a file is uploaded.
#[derive(Clone, Copy)]
pub(crate) struct Trading { pub current: Memo<Value>, pub simple: bool, pub mark: fn(&Value) -> AnyView }

/// Tiny A4 page with a header bar and lines of text: the Simple agreement page template.
fn simple_thumb() -> AnyView {
    view! {
        <span class="h-10 w-8 shrink-0 rounded-sm bg-white flex flex-col gap-[3px] p-1" aria-hidden="true">
            <span class="h-[3px] w-full rounded-[1px] bg-[#1268DC]"></span>
            {[100, 80, 100, 60, 90].into_iter().map(|w| view! { <span class="h-[2px] rounded-[1px] bg-[#C9CED6]" style=format!("width: {w}%")></span> }).collect_view()}
        </span>
    }.into_any()
}

/// The Logo and Page template rows with Upload / Replace / Remove (and Preview once a page template is set).
/// `on_change` gets the new value; the caller decides whether to keep it (templates and settings save straight away).
#[allow(clippy::too_many_arguments)]
pub(crate) fn brand_rows(value: RwSignal<Value>, on_change: Callback<Value>, locked: bool, busy: Signal<bool>, stack: bool, section: bool, trading: Option<Trading>) -> impl IntoView {
    let error = RwSignal::new(None::<String>);
    let uploading = RwSignal::new(None::<&'static str>);
    let disabled = move || locked || busy.get() || uploading.get().is_some();
    let clean = |n: String| n.replace('™', "");

    let row = move |kind: &'static str| {
        let logo = kind == "logo";
        let input = NodeRef::<leptos::html::Input>::new();
        let f = move || { let v = value.with(|v| v[kind].clone()); (!v.is_null()).then_some(v) };
        let simple = trading.is_some_and(|t| t.simple);
        let pick = move |ev: leptos::ev::Event| {
            let el: web_sys::HtmlInputElement = event_target(&ev);
            let Some(file) = el.files().and_then(|l| l.get(0)) else { return };
            el.set_value("");
            error.set(None);
            if file.size() > if logo { LOGO_MAX } else { LETTER_MAX } {
                error.set(Some(if logo { "Logos can be up to 1 MB." } else { "Page templates can be up to 5 MB." }.into()));
                return;
            }
            uploading.set(Some(kind));
            spawn_local(async move {
                let name: String = file.name().chars().take(200).collect();
                let r = api::post_file::<Value>(&format!("/api/contracts/branding?kind={kind}"), &file, &enc(&name)).await;
                uploading.try_set(None);
                match r {
                    Ok(v) => {
                        let mut next = value.get_untracked();
                        next[kind] = json!({ "ref": v["ref"], "name": v["name"] });
                        on_change.run(next);
                    }
                    Err(e) => if !e.signed_out() { error.try_set(Some(if e.error.is_empty() { "Upload failed. Try again.".into() } else { e.error })); },
                }
            });
        };
        let buttons = move || (!locked).then(|| view! {
            <div class="flex flex-wrap gap-2">
                {move || (!logo && f().is_some()).then(|| view! {
                    <a href=preview_href(&value.get()) target="_blank" rel="noopener noreferrer" class="btn-secondary btn-sm">"Preview"</a>
                })}
                <button type="button" class="btn-secondary btn-sm" disabled=disabled on:click=move |_| { if let Some(i) = input.get() { i.click(); } }>
                    {move || if uploading.get() == Some(kind) { "Uploading…" } else if f().is_some() || (trading.is_some() && (logo || simple)) { "Replace" } else { "Upload" }}
                </button>
                {move || f().is_some().then(|| view! {
                    <button type="button" class="btn-ghost btn-sm text-muted" disabled=disabled
                        on:click=move |_| { let mut n = value.get_untracked(); n[kind] = Value::Null; on_change.run(n); }>"Remove"</button>
                })}
            </div>
        });
        let thumb = move || match (logo, f()) {
            (true, Some(v)) => view! {
                <span class="size-9 shrink-0 rounded-md bg-white grid place-items-center overflow-hidden">
                    <img src=file_href(&s(&v, "ref")) alt="" class="max-h-full max-w-full object-contain" />
                </span>
            }.into_any(),
            (true, None) => match trading {
                Some(t) => view! { <span class="size-9 shrink-0 rounded-md bg-white grid place-items-center overflow-hidden">{(t.mark)(&t.current.get())}</span> }.into_any(),
                None => view! { <span class="size-9 shrink-0 rounded-md bg-white grid place-items-center"><span class="text-xs text-ink/50">"—"</span></span> }.into_any(),
            },
            (false, None) if simple => simple_thumb(),
            (false, file) => view! {
                <span class="h-10 w-8 shrink-0 rounded-sm bg-white grid place-items-center">
                    <Svg html=lucide(lucide::FILE_TEXT, if file.is_some() { "size-4 text-brand" } else { "size-4 text-ink/40" }) />
                </span>
            }.into_any(),
        };
        let title = move || match f() {
            Some(v) => s(&v, "name"),
            None if logo => match trading { Some(t) => { let c = t.current.get(); c["logoName"].as_str().map(String::from).unwrap_or(s(&c, "name")) }, None => "No logo".into() },
            None => match trading { Some(t) if simple => format!("Simple · {}", clean(s(&t.current.get(), "name"))), _ => "No page template".into() },
        };
        let sub = move || match (logo, f().is_some()) {
            (true, true) => "PNG · this contract only".to_string(),
            (true, false) => match trading {
                Some(t) => { let c = t.current.get(); format!("From {}{}", clean(s(&c, "name")), if c["logoName"].is_string() { " · PNG" } else { "" }) }
                None => "PNG, up to 1 MB · initials are shown instead".into(),
            },
            (false, true) => "PDF · A4".into(),
            (false, false) => if simple { "Default · A4".into() } else { "PDF, up to 5 MB".into() },
        };
        view! {
            <div class="flex flex-col gap-2">
                <span class="text-xs leading-[1.5] text-muted">{if logo { "Logo" } else { "Page template" }}</span>
                <div class=if section { "flex flex-wrap items-center gap-3" } else { "flex flex-wrap items-center gap-3 rounded-xl border border-hover bg-surface-2 p-3" }>
                    {thumb}
                    <span class="flex-1 min-w-[140px] flex flex-col">
                        <span class="text-sm leading-[1.5] font-semibold truncate">{title}</span>
                        <span class="text-xs leading-[1.5] text-muted">{sub}</span>
                    </span>
                    {locked.then(|| view! { <span aria-label="Locked by the template"><Svg html=lucide(lucide::LOCK, "size-4 text-muted shrink-0") /></span> })}
                    {(!stack).then(buttons)}
                </div>
                {stack.then(buttons)}
                <input node_ref=input type="file" class="sr-only" tabindex="-1" aria-label=if logo { "Upload a logo" } else { "Upload a page template" }
                    accept=if logo { "image/png" } else { "application/pdf" } on:change=pick />
            </div>
        }
    };
    view! {
        {row("logo")}
        {row("letterhead")}
        {move || error.get().map(|e| view! { <p class="text-xs text-delayed" role="alert">{e}</p> })}
    }
}

/// Saves straight away (templates, settings): shows the new value, puts the old one back if the server refuses.
pub(crate) fn save_now(value: RwSignal<Value>, busy: RwSignal<bool>, path: String, ok: &'static str, then: Option<Callback<Value>>) -> Callback<Value> {
    let t = ui::toasts();
    Callback::new(move |next: Value| {
        let prev = value.get_untracked();
        value.set(next.clone());
        busy.set(true);
        let path = path.clone();
        spawn_local(async move {
            let r = api::post::<Value, _>(&path, &refs(&next)).await;
            busy.try_set(false);
            match r {
                Ok(_) => { t.success(ok); if let Some(f) = then { f.run(next); } }
                Err(e) => { value.try_set(prev); if !e.signed_out() { t.error(e.error); } }
            }
        });
    })
}

/// Settings → Invoicing & VAT. Only the contract branding default is in the Rust build; the invoicing and VAT rules
/// on this page come with Finance.
#[component]
pub fn InvoicingSettings() -> impl IntoView {
    let data = LocalResource::new(|| api::get::<Value>("/api/settings/contract-branding"));
    view! {
        <div class="page space-y-8">
            <div class="flex flex-col gap-1">
                <h1 class="h1">"Invoicing & VAT"</h1>
                <p class="text-xs leading-[1.5] text-muted">"Invoice numbering and VAT rules aren’t in the Rust build yet. Contract branding is below."</p>
            </div>
            {move || data.get().map(|r| match r {
                Ok(d) => {
                    let value = RwSignal::new(d["branding"].clone());
                    let busy = RwSignal::new(false);
                    let change = save_now(value, busy, "/api/settings/contract-branding".into(), "Contract branding saved", None);
                    view! {
                        <section class="flex flex-col gap-4 min-w-0 max-w-2xl" aria-labelledby="branding-title">
                            <div class="flex flex-col gap-1">
                                <h2 id="branding-title" class="text-base leading-[1.4] font-semibold max-md:text-[17px]">"Contract branding"</h2>
                                <p class="text-xs leading-[1.5] text-muted max-md:text-[13px]">"Shown on every page of the PDF and on the signing page."</p>
                            </div>
                            <div class="rounded-xl bg-surface p-5 flex flex-col gap-4">
                                {brand_rows(value, change, false, busy.into(), false, true, None)}
                                <p class="text-xs leading-[1.5] text-muted">"Workspace default for contracts. New contracts use it unless the sender changes it; contracts made from a template with its own branding use the template’s. Sent contracts keep the branding they were sent with."</p>
                            </div>
                        </section>
                    }.into_any()
                }
                Err(e) if e.signed_out() => ().into_any(),
                Err(e) => view! { <div class="card p-6 text-sm text-muted" role="alert">{e.error}</div> }.into_any(),
            })}
        </div>
    }
}
