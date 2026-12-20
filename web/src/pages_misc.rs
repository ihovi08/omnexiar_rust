//! Contract "Preview PDF" (app/(app)/contracts/[id]/preview) and the client's invoice pay page
//! (app/(app)/invoices/[id]): a desktop PDF viewer with a white-page fallback on phones, and the invoice with its
//! lines, totals, bank details and the Wise Quick Pay link.
use crate::api;
use crate::ui::{lucide, toasts, Svg};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::use_params_map;
use serde_json::Value;
use wasm_bindgen::{JsCast, JsValue};

fn s(v: &Value, k: &str) -> String { v[k].as_str().unwrap_or("").to_string() }

fn load(url: String) -> RwSignal<Option<Result<Value, api::ApiErr>>> {
    let data = RwSignal::new(None);
    spawn_local(async move {
        match api::get::<Value>(&url).await {
            Err(e) if e.signed_out() => {}
            r => { data.try_set(Some(r)); }
        }
    });
    data
}

fn wait(data: RwSignal<Option<Result<Value, api::ApiErr>>>, f: impl Fn(Value) -> AnyView + Send + Sync + 'static) -> impl IntoView {
    move || match data.get() {
        None => view! { <div class="page"><p class="text-sm text-muted">"Loading…"</p></div> }.into_any(),
        Some(Err(e)) if e.status == 404 => crate::chat_parts::not_found().into_any(),
        Some(Err(e)) => view! { <div class="page"><p class="text-sm text-muted" role="alert">{e.error}</p></div> }.into_any(),
        Some(Ok(v)) => f(v),
    }
}

#[component]
pub fn ContractPreview() -> impl IntoView {
    let id = use_params_map().with_untracked(|p| p.get("id").unwrap_or_default());
    let data = load(format!("/api/contracts/{id}/preview-page"));
    view! {
        {wait(data, |c| {
            let (title, src, file) = (s(&c, "title"), s(&c, "src"), s(&c, "file"));
            let (src1, src2, src3, obj) = (src.clone(), src.clone(), src.clone(), format!("{src}#view=FitH"));
            let (label1, label2) = (format!("{title} preview"), format!("{title} preview"));
            let blocks = c["blocks"].as_array().cloned().unwrap_or_default();
            view! {
                // Phones: the contract as a page, then the real PDF in the phone's viewer.
                <div class="md:hidden px-4 pt-4 pb-8 flex flex-col gap-4">
                    <article aria-label=label1
                        class="rounded bg-white px-4 py-5 text-ink shadow-[0_8px_24px_rgba(0,0,0,0.4)] [&_*]:!text-ink [&_h2]:!text-[20px] [&_h2]:!leading-[1.3] [&_h3]:!text-[15px] [&_:is(p,li)]:!text-[15px] [&_:is(p,li)]:!leading-[1.5]">
                        <p class="mb-3 text-[15px] leading-[1.4] font-semibold" style=format!("color:{}", s(&c, "navy"))>{s(&c, "brandName")}</p>
                        {crate::contracts::document_body(blocks)}
                    </article>
                    <p class="text-center text-[13px] leading-[1.5] text-muted">"The PDF adds the logo, page template and footer. Unfilled {{placeholders}} are shown as they are."</p>
                    <a href=src1 target="_blank" rel="noopener noreferrer" class="inline-flex items-center justify-center min-h-12 w-full px-6 rounded-full bg-brand text-white text-[15px] font-semibold">"Open PDF"</a>
                    <a href=src2 download=file class="inline-flex items-center justify-center min-h-12 w-full px-6 rounded-full bg-surface-2 text-fg text-[15px] font-semibold">"Download"</a>
                </div>
                // Desktop: the PDF in the browser's viewer.
                <div class="max-md:hidden flex flex-col h-[calc(100dvh-64px)]">
                    <h1 class="px-6 pt-6 pb-3 h1">"Preview PDF "<span class="text-muted font-normal">{format!("· {}", title.clone())}</span></h1>
                    <div class="flex-1 min-h-0 px-6 flex flex-col gap-3">
                        <object data=obj type="application/pdf" aria-label=label2 class="flex-1 min-h-0 w-full rounded-lg bg-white">
                            <div class="h-full rounded-2xl bg-surface border border-line p-5 flex flex-col items-center justify-center gap-3 text-center">
                                <p class="text-[17px] leading-[1.4] font-semibold">"This browser can’t show the PDF here"</p>
                                <a href=src3 target="_blank" rel="noopener noreferrer" class="btn-primary">"Open PDF"</a>
                            </div>
                        </object>
                        <p class="text-center text-[13px] leading-[1.5] text-muted pb-3">"Preview only: unfilled {{placeholders}} are shown as they are."</p>
                    </div>
                </div>
            }.into_any()
        })}
    }
}

const COPY: &str = crate::ui::lucide::COPY;

/// Copy button for one bank detail (components/finance/PortalCopy.tsx).
fn copy_button(label: String, value: String) -> impl IntoView {
    let t = toasts();
    let copied = RwSignal::new(false);
    let aria = format!("Copy {}", label.to_lowercase());
    view! {
        <button type="button" class="btn-ghost btn-sm !px-2 min-h-11 shrink-0" aria-label=aria on:click=move |_| {
            if copy_text(&value) { copied.set(true); t.success(format!("{label} copied")); } else { t.error("Couldn’t copy — select the text instead"); }
        }>
            {move || if copied.get() { view! { <Svg html=lucide(crate::ui::lucide::CHECK, "size-3.5 text-delivered") /> }.into_any() } else { view! { <Svg html=lucide(COPY, "size-3.5") /> }.into_any() }}
        </button>
    }
}

fn js_get(o: &JsValue, k: &str) -> JsValue { js_sys::Reflect::get(o, &JsValue::from_str(k)).unwrap_or(JsValue::UNDEFINED) }
fn copy_text(text: &str) -> bool {
    let nav = js_get(&window().into(), "navigator");
    let clip = js_get(&nav, "clipboard");
    match js_get(&clip, "writeText").dyn_into::<js_sys::Function>() { Ok(f) => f.call1(&clip, &JsValue::from_str(text)).is_ok(), Err(_) => false }
}

#[component]
pub fn InvoicePage() -> impl IntoView {
    let id = use_params_map().with_untracked(|p| p.get("id").unwrap_or_default());
    let data = load(format!("/api/invoice-page/{id}"));
    view! {
        {wait(data, |inv| {
            let paid = inv["paid"] == true;
            let lines = inv["lines"].as_array().cloned().unwrap_or_default();
            let bank = inv["bank"].as_array().cloned().unwrap_or_default();
            let meta = s(&inv, "meta");
            let pay_link = inv["payLink"].as_str().filter(|l| !l.is_empty()).map(str::to_string);
            let total = s(&inv, "total");
            view! {
                <div class="min-h-full bg-ink text-fg flex flex-col" data-invoice-page="">
                    <div class="h-11 px-6 flex items-center gap-2 border-b border-line text-xs text-muted">
                        <Svg html=lucide(crate::ui::lucide::LOCK, "size-3.5 text-delivered") /><span class="flex-1 truncate">{s(&inv, "client")}</span>
                        <A href="/invoices" attr:class="text-brand-text hover:underline inline-flex items-center min-h-11">"All invoices"</A>
                    </div>
                    <div class="flex-1 w-full max-w-[560px] mx-auto px-6 pt-6 pb-6 flex flex-col gap-6">
                        <div class="flex flex-col gap-2">
                            <p class="text-sm leading-[1.5] text-muted">{s(&inv, "number")}</p>
                            <div class="flex items-start gap-3">
                                <h1 class="flex-1 text-[48px] leading-[1.1] font-bold tracking-[-1px] tabular-nums">{total.clone()}</h1>
                                <span class=format!("{} text-xs font-medium mt-3", s(&inv, "tag"))>{s(&inv, "status")}</span>
                            </div>
                            {(!meta.is_empty()).then(|| view! { <p class="text-sm leading-[1.5] text-muted">{meta.clone()}</p> })}
                        </div>
                        {(!lines.is_empty()).then(|| view! {
                            <section class="card p-6 flex flex-col gap-3" aria-label="Invoice lines">
                                <h2 class="eyebrow text-muted">"What this covers"</h2>
                                <ul class="flex flex-col divide-y divide-line">
                                    {lines.iter().map(|l| view! {
                                        <li class="flex items-baseline gap-3 py-2 first:pt-0 last:pb-0 text-sm">
                                            <span class="flex-1 min-w-0 break-words">{s(l, "description")}<span class="block text-xs text-muted tabular-nums">{s(l, "detail")}</span></span>
                                            <span class="tabular-nums">{s(l, "amount")}</span>
                                        </li>
                                    }).collect_view()}
                                </ul>
                            </section>
                        })}
                        <section class="card p-6 flex flex-col gap-3" aria-label="Amount">
                            <div class="flex text-sm"><span class="flex-1 text-muted">"Subtotal"</span><span class="tabular-nums">{s(&inv, "subtotal")}</span></div>
                            <div class="flex text-sm"><span class="flex-1 text-muted">{s(&inv, "vatLabel")}</span><span class="tabular-nums">{s(&inv, "vat")}</span></div>
                            <div class="flex items-baseline font-semibold"><span class="flex-1 text-base">{if paid { "Total paid" } else { "Total due" }}</span><span class="text-xl tabular-nums">{total}</span></div>
                        </section>
                        {(!paid).then(|| view! {
                            <h2 class="eyebrow text-muted">"Pay by bank transfer"</h2>
                            <section class="card p-6 flex flex-col gap-3" aria-label="Bank details">
                                {bank.iter().map(|r| {
                                    let (k, shown, raw) = (r[0].as_str().unwrap_or("").to_string(), r[1].as_str().unwrap_or("").to_string(), r[2].as_str().unwrap_or("").to_string());
                                    view! {
                                        <div class="flex items-center gap-3 text-sm">
                                            <span class="w-[104px] text-muted shrink-0">{k.clone()}</span><span class="flex-1 min-w-0 break-all">{shown}</span>
                                            {copy_button(k, raw)}
                                        </div>
                                    }
                                }).collect_view()}
                            </section>
                            <p class="text-sm leading-[1.5] text-muted">"Paid already? Use the reference above and we’ll mark it paid when it arrives — no need to email us."</p>
                        })}
                        {paid.then(|| view! { <p class="text-sm leading-[1.5] text-muted">{format!("Thank you — paid {}.", s(&inv, "paidOn"))}</p> })}
                    </div>
                    <footer class="sticky bottom-0 border-t border-line bg-surface">
                        <div class="max-w-[560px] mx-auto px-6 pt-4 pb-6 flex flex-col gap-2">
                            {(!paid).then(|| match pay_link.clone() {
                                Some(link) => view! {
                                    <a href=link target="_blank" rel="noopener noreferrer" class="btn-primary w-full text-base grid place-items-center">"Pay with Wise"</a>
                                    <div class="text-xs leading-[1.5] text-muted text-center">"Opens Wise with the amount and reference filled in. Pay by card, bank or your Wise account."</div>
                                }.into_any(),
                                None => view! { <div class="text-xs leading-[1.5] text-muted text-center">"Please pay by bank transfer with the details above, using the invoice number as the reference."</div> }.into_any(),
                            })}
                            <div class="text-xs leading-[1.5] text-muted text-center">
                                "Bank transfer · "<a href=s(&inv, "pdf") class="text-brand-text underline-offset-2 hover:underline inline-flex items-center min-h-11">"Download PDF"</a>
                            </div>
                        </div>
                    </footer>
                </div>
            }.into_any()
        })}
    }
}
