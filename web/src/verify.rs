//! Public document verification (src/app/verify/page.tsx + components/contracts/VerifyClient.tsx): anyone can
//! upload a sealed PDF; the server checks its PAdES seal and matches its fingerprint against the sealed contracts.
use crate::ui::{lucide, Svg};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::Value;
use wasm_bindgen::JsCast;

const UPLOAD: &str = r#"<path d="M12 3v12"/><path d="m17 8-5-5-5 5"/><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/>"#;
const CIRCLE_QUESTION: &str = r#"<circle cx="12" cy="12" r="10"/><path d="M9.09 9a3 3 0 0 1 5.83 1c0 2-3 3-3 3"/><path d="M12 17h.01"/>"#;

fn s(v: &Value, k: &str) -> String { v[k].as_str().unwrap_or("").to_string() }
fn b(v: &Value, k: &str) -> bool { v[k].as_bool().unwrap_or(false) }

#[component]
pub fn VerifyPage() -> impl IntoView {
    let seal = LocalResource::new(|| async { crate::api::get::<Value>("/api/verify/seal").await.unwrap_or(Value::Null) });
    view! {
        <div class="min-h-screen bg-ink">
            <header class="bg-surface border-b border-line">
                <div class="px-6 md:px-8 h-16 flex items-center gap-3">
                    <a href="/" aria-label="Omnexiar home"><img src="/brand/omnexiar-lockup-white.svg" alt="Omnexiar" height="21" width="130" class="block w-auto select-none" style="height:21px" /></a>
                    <span class="h-5 w-px bg-line-strong" />
                    <span class="text-sm leading-[1.5] text-muted">"Document verification"</span>
                </div>
            </header>
            <main class="max-w-[800px] mx-auto px-4 pt-8 pb-12 md:pt-12 md:pb-20 space-y-6">
                <div class="flex flex-col gap-2">
                    <h1 class="h1">"Verify a signed document"</h1>
                    <p class="text-base leading-[1.5] text-muted max-w-[666px]">"Upload a PDF signed through Omnexiar. We check its embedded digital seal and match its fingerprint against our records. The file is processed in memory and not stored."</p>
                </div>
                <VerifyClient />
                <div class="rounded-xl bg-surface-2 border border-hover p-5 text-sm leading-[1.5] text-muted space-y-1.5">
                    <h2 class="text-base leading-[1.4] font-semibold text-fg">"Verify independently"</h2>
                    <p class="max-w-[582px]">"Open the PDF in Adobe Acrobat or any PAdES-aware reader to check the seal yourself."</p>
                    {move || seal.get().filter(|v| v.is_object()).map(|v| view! {
                        <p class="text-xs leading-[1.5]">"Our seal certificate: "{s(&v, "subject")}</p>
                        <p class="text-xs leading-[1.5] text-faint break-all">"SHA-256 fingerprint: "{s(&v, "fingerprint")}</p>
                        {b(&v, "selfSigned").then(|| view! {
                            <p class="text-xs leading-[1.5]">"This deployment uses a self-signed seal, so Acrobat will show the signer identity as “unknown” until you trust the certificate above. The integrity check is still valid."</p>
                        })}
                    })}
                </div>
            </main>
        </div>
    }
}

/// Sends the file itself as the request body (the server reads it in memory).
async fn check_file(file: web_sys::File) -> Result<Value, String> {
    let req = gloo_net::http::Request::post("/api/verify").header("content-type", "application/pdf").body(file).map_err(|e| e.to_string())?;
    let r = req.send().await.map_err(|_| "Can't reach the server".to_string())?;
    let ok = r.ok();
    let status = r.status();
    let v: Value = r.json().await.unwrap_or(Value::Null);
    if ok { Ok(v) } else if status == 413 && v.is_null() { Err("File too large (max 20 MB)".into()) } else { Err(v["error"].as_str().unwrap_or("Verification failed").to_string()) }
}

#[component]
fn VerifyClient() -> impl IntoView {
    let res = RwSignal::new(None::<Value>);
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let drag = RwSignal::new(false);
    let file_name = RwSignal::new(String::new());

    let check = move |file: Option<web_sys::File>| {
        let Some(file) = file else { return };
        busy.set(true);
        error.set(None);
        res.set(None);
        file_name.set(file.name());
        spawn_local(async move {
            let r = check_file(file).await;
            busy.try_set(false);
            match r { Ok(v) => { res.try_set(Some(v)); } Err(e) => { error.try_set(Some(e)); } }
        });
    };

    view! {
        <div class="space-y-6">
            <label
                on:dragover=move |e: web_sys::DragEvent| { e.prevent_default(); drag.set(true); }
                on:dragleave=move |_| drag.set(false)
                on:drop=move |e: web_sys::DragEvent| {
                    e.prevent_default();
                    drag.set(false);
                    check(e.data_transfer().and_then(|d| d.files()).and_then(|f| f.get(0)));
                }
                class=move || format!("rounded-xl bg-surface p-10 flex flex-col items-center gap-2 border-[1.5px] border-dashed cursor-pointer text-center transition {}",
                    if drag.get() { "border-focus bg-brand-subtle" } else { "border-line-strong hover:border-focus/60" })
            >
                <Svg html=lucide(UPLOAD, "size-7 text-brand-text") />
                <span class="text-sm leading-[1.5] font-semibold">{move || if busy.get() { "Checking…" } else { "Drop a signed PDF here or click to choose" }}</span>
                <span class="text-xs leading-[1.5] text-faint">"PDF up to 20 MB"</span>
                <input type="file" accept="application/pdf,.pdf" class="hidden" on:change=move |e| {
                    let input: web_sys::HtmlInputElement = e.target().unwrap().unchecked_into();
                    check(input.files().and_then(|f| f.get(0)));
                    input.set_value("");
                } />
            </label>
            {move || error.get().map(|e| view! { <p class="text-sm text-delayed">{e}</p> })}
            {move || res.get().map(|r| result_view(&r, &file_name.get()))}
        </div>
    }
}

fn result_view(r: &Value, file_name: &str) -> impl IntoView {
    let verdict = s(r, "verdict");
    let (icon, title, text) = match verdict.as_str() {
        "VALID" => (crate::ui::lucide::SHIELD_CHECK, "Authentic", "This is the exact sealed document on our records. Its digital seal is valid."),
        "VALID_SEAL_UNKNOWN_RECORD" => (crate::ui::lucide::SHIELD_CHECK, "Valid seal, no matching record", "The seal is ours and the signed content is intact, but this file isn't byte-for-byte identical to our stored copy."),
        "TAMPERED" => (crate::ui::lucide::TRIANGLE_ALERT, "Modified after signing", "The file no longer matches its digital seal (content was changed or added after signing). Do not rely on it."),
        _ => (CIRCLE_QUESTION, "Not recognised", "This file wasn't sealed by Omnexiar, or its seal couldn't be read."),
    };
    let tone = match verdict.as_str() { "VALID" => "text-delivered fill-delivered/40", "TAMPERED" => "text-delayed", _ => "text-warning" };
    let sig = &r["signature"];
    let rec = r["record"].clone();
    let seal_ok = b(sig, "signatureValid") && b(sig, "issuedByUs");
    let intact = b(sig, "integrity") && b(sig, "coversWholeFile");
    let seal_text = if b(sig, "hasSignature") {
        if b(sig, "issuedByUs") { "The seal was applied by Omnexiar and its certificate checks out." } else { "The file is signed, but not by the Omnexiar seal." }
    } else { "No embedded digital signature was found." };
    let record_text = if rec.is_object() {
        format!("This fingerprint matches envelope {} completed in our system{}.", s(&rec, "envelopeId"), if b(&rec, "auditChainIntact") { "" } else { " (audit trail chain broken)" })
    } else { "This exact file isn't one of the sealed documents we stored.".into() };
    let sealed_at = sig["signingTimeLabel"].as_str().map(|t| format!("Sealed at {t} by {}", s(sig, "signer")));
    let signers: Vec<String> = rec["signers"].as_array().map(|a| a.iter().map(|x| format!("✓ {} — {} via {}",
        s(x, "name"), x["signedAt"].as_str().unwrap_or("—"), if x["authMethod"] == "SESSION" { "workspace login" } else { "email code" })).collect()).unwrap_or_default();
    view! {
        <div class="rounded-xl p-6 space-y-4 bg-surface">
            <div class="flex gap-2.5 items-center">
                <Svg html=lucide(icon, &format!("size-6 shrink-0 {tone}")) />
                <p class="text-xl leading-[1.3] font-semibold">{title}{(!file_name.is_empty()).then(|| format!(" — {file_name}"))}</p>
            </div>
            {(verdict != "VALID").then(|| view! { <p class="text-sm leading-[1.5] text-muted">{text}</p> })}
            <ul class="space-y-4">
                {check_row(seal_ok, if seal_ok { "Digital seal is valid" } else { "Digital seal is not valid" }, seal_text.to_string())}
                {check_row(intact, if intact { "Unchanged since sealing" } else { "Changed after sealing" },
                    (if intact { "The bytes covered by the seal match exactly — nothing was edited after signing." } else { "Content was changed or added after the seal was applied." }).to_string())}
                {check_row(rec.is_object(), if rec.is_object() { "Matches our records" } else { "No matching record" }, record_text)}
            </ul>
            <div class="border-t border-line pt-3 space-y-1 text-xs leading-[1.5] text-muted">
                {sealed_at.map(|t| view! { <p>{t}</p> })}
                {rec.is_object().then(|| view! { <p>{format!("Envelope {} · completed {}", s(&rec, "envelopeId"), s(&rec, "completedAt"))}</p> })}
                {signers.into_iter().map(|t| view! { <p>{t}</p> }).collect_view()}
                <p class="break-all">"File SHA-256: "{s(r, "sha256")}</p>
            </div>
        </div>
    }
}

fn check_row(ok: bool, title: &'static str, text: String) -> impl IntoView {
    view! {
        <li class="flex gap-3">
            <span class=format!("size-6 shrink-0 rounded-full grid place-items-center {}", if ok { "bg-delivered-bg text-delivered" } else { "bg-delayed-bg text-delayed" })>
                <Svg html=crate::ui::lucide_w(if ok { crate::ui::lucide::CHECK } else { crate::ui::lucide::X }, "size-3.5", 3.0) />
            </span>
            <span class="flex flex-col gap-0.5 text-sm leading-[1.5]"><span class="font-semibold text-fg">{title}</span><span class="text-muted">{text}</span></span>
        </li>
    }
}
