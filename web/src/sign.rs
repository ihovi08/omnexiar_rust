//! The public signing page (src/app/sign/[token]/page.tsx, components/contracts/SigningPanel.tsx,
//! SignedPagePreview.tsx, signature-upload.ts). Figma section 09: Read → Verify identity → Sign → Preview.
//! Nothing is signed until "Sign contract" on the Preview step; the server signs with exactly the image previewed.
//! Not ported: the phone-only flow (MobileSign.tsx); phones get this page.
use crate::api;
use crate::signature_clean::{clean_signature, Rgba};
use crate::ui::{lucide, Prompt, Svg};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::hooks::use_params_map;
use serde_json::{json, Value};
use wasm_bindgen::{closure::Closure, Clamped, JsCast};
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, HtmlImageElement};

const INK: &str = "#0A1F44";
const SCRIPT: &str = "'Brush Script MT','Segoe Script','Snell Roundhand',cursive";
const MAX_UPLOAD: f64 = 2.0 * 1024.0 * 1024.0;
const MAIL: &str = r#"<rect width="20" height="16" x="2" y="4" rx="2"/><path d="m22 7-8.97 5.7a1.94 1.94 0 0 1-2.06 0L2 7"/>"#;
const PEN_LINE: &str = r#"<path d="M13 21h8"/><path d="M21.174 6.812a1 1 0 0 0-3.986-3.987L3.842 16.174a2 2 0 0 0-.5.83l-1.321 4.352a.5.5 0 0 0 .623.622l4.353-1.32a2 2 0 0 0 .83-.497z"/>"#;
const TYPE: &str = r#"<polyline points="4 7 4 4 20 4 20 7"/><line x1="9" x2="15" y1="20" y2="20"/><line x1="12" x2="12" y1="4" y2="20"/>"#;
const UPLOAD: &str = r#"<path d="M12 3v12"/><path d="m17 8-5-5-5 5"/><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/>"#;
const EXTERNAL: &str = r#"<path d="M15 3h6v6"/><path d="M10 14 21 3"/><path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"/>"#;

fn s(v: &Value, k: &str) -> String { v[k].as_str().unwrap_or("").to_string() }
fn b(v: &Value, k: &str) -> bool { v[k].as_bool().unwrap_or(false) }

#[component]
pub fn SignPage() -> impl IntoView {
    let params = use_params_map();
    let token = move || params.read().get("token").unwrap_or_default();
    let tick = RwSignal::new(0u32);
    let data = LocalResource::new(move || {
        let t = token();
        tick.track();
        async move { api::get::<Value>(&format!("/api/sign/{t}")).await }
    });
    let reload = Callback::new(move |_| tick.update(|t| *t += 1));
    view! {
        {move || match data.get() {
            None => view! { <div class="min-h-screen bg-ink" /> }.into_any(),
            Some(Err(e)) => shell(&Value::Null, view! { <div class="card p-8 text-center text-sm text-delayed">{e.error}</div> }.into_any()),
            Some(Ok(d)) => page_view(d, token(), reload),
        }}
    }
}

/// The contract's "Trading as" brand in the header (logo + name on a white chip), else Omnexiar.
fn brand_mark(brand: &Value) -> AnyView {
    if brand.is_null() || s(brand, "kind") == "OMNEXIAR" {
        return view! { <img src="/brand/omnexiar-lockup-white.svg" alt="Omnexiar" height="21" width="130" class="block w-auto select-none" style="height:21px" /> }.into_any();
    }
    let logo = (b(brand, "hasLogo") && brand["id"].is_string()).then(|| format!("/api/brand/{}/logo", s(brand, "id")));
    view! {
        <span class="inline-flex items-center gap-2 rounded-lg bg-white px-2.5 h-9">
            {logo.map(|src| view! { <img src=src alt="" aria-hidden="true" class="h-5 w-auto" /> })}
            <span class="text-sm font-semibold" style=format!("color:{}", s(brand, "navy"))>{s(brand, "name")}</span>
        </span>
    }.into_any()
}

fn shell(brand: &Value, body: AnyView) -> AnyView {
    view! {
        <div class="min-h-screen bg-ink">
            <header class="bg-surface border-b border-line"><div class="px-6 md:px-8 h-16 flex items-center gap-3">
                {brand_mark(brand)}<span class="h-5 w-px bg-line-strong" /><span class="text-sm leading-[1.5] text-muted">"Secure e-signature"</span>
            </div></header>
            <main class="max-w-[800px] mx-auto px-4 pt-8 pb-12 md:pt-12 md:pb-20">{body}</main>
        </div>
    }.into_any()
}

fn page_view(d: Value, token: String, reload: Callback<()>) -> AnyView {
    let brand = d["brand"].clone();
    match s(&d, "state").as_str() {
        "invalid" => shell(&Value::Null, dead_end(&Value::Null, "We couldn’t find a contract for this link.".into(),
            "Links stop working when the sender voids the contract or sends a new version, or if the link was copied incompletely. Nothing was signed with it.".into(),
            "Need a new link? Ask the person who sent you the contract to send it again.".into(), None, false)),
        "closed" => {
            let email = d["email"].as_str().map(|e| format!("mailto:{e}?subject={}", js_sys::encode_uri_component(&s(&d, "subject"))));
            shell(&brand, dead_end(&brand, s(&d, "line"), s(&d, "why"), s(&d, "ask"), email, b(&d, "portal")))
        }
        "sign" => shell(&brand, view! { <DesktopSign d=d token=token reload=reload /> }.into_any()),
        st => {
            let done = st == "done";
            let completed = b(&d, "completed");
            let title = format!("{}{}", s(&d, "title"), if done { d["signedAt"].as_str().map(|t| format!(" · signed {t}")).unwrap_or_default() } else { String::new() });
            shell(&brand, view! {
                <div class="card p-8 text-center flex flex-col items-center gap-3">
                    {done.then(|| view! {
                        <div class="self-stretch flex flex-col gap-1.5 text-left">
                            <div class="flex gap-1.5" aria-hidden="true">{(0..4).map(|_| view! { <span class="h-1 flex-1 rounded-[2px] bg-brand" /> }).collect_view()}</div>
                            <p class="text-xs leading-[1.5] text-faint">"All 4 steps done"</p>
                        </div>
                        <span class="size-14 rounded-full bg-delivered-bg grid place-items-center"><Svg html=lucide(lucide::CIRCLE_CHECK, "size-7 text-delivered") /></span>
                    })}
                    <h1 class="text-2xl leading-[1.25] font-bold tracking-[-0.12px]">{if done { "You signed this document ✓" } else { "Not your turn yet" }}</h1>
                    <p class="text-sm leading-[1.5] text-muted">{title}</p>
                    <p class="text-sm leading-[1.5] text-muted">{if !done { "This contract is signed in order. We’ll email you when it’s ready for you." }
                        else if completed { "Everyone has signed. Download your sealed copy below." } else { "We’ll email you the sealed copy once everyone has signed." }}</p>
                    <div class="flex gap-3">
                        {(done && completed).then(|| view! { <a href=format!("/api/sign/{token}/pdf") download="" rel="external" class="btn-primary">"Download signed PDF"</a> })}
                        <a href="/verify" class="btn-secondary">"Verify a document"</a>
                        {b(&d, "signedIn").then(|| view! { <a href="/dashboard" class="btn-secondary">"Back to Overview"</a> })}
                    </div>
                </div>
            }.into_any())
        }
    }
}

/// Figma 2482:23063: what happened, why links stop working, who to ask.
fn dead_end(brand: &Value, line: String, why: String, ask: String, email: Option<String>, portal: bool) -> AnyView {
    let omnexiar = brand.is_null() || s(brand, "kind") == "OMNEXIAR";
    let who = if omnexiar { "the sender".to_string() } else { s(brand, "name") };
    view! {
        <div class="card p-8 text-center flex flex-col items-center gap-3">
            <h1 class="text-2xl leading-[1.25] font-bold tracking-[-0.12px]">"This signing link no longer works"</h1>
            <p class="text-sm leading-[1.5] text-muted">{line}</p>
            <p class="text-sm leading-[1.5] text-muted text-center text-balance max-w-[580px]">{why}</p>
            {(email.is_some() || portal).then(|| view! {
                <div class="flex flex-wrap justify-center gap-3 mt-1">
                    {email.map(|href| view! { <a href=href rel="external" class="btn-primary">{format!("Email {who}")}</a> })}
                    {portal.then(|| view! { <a href="/portal" rel="external" class="btn-secondary">"Open your portal"</a> })}
                </div>
            })}
            <p class="text-sm leading-[1.5] text-muted">{ask}</p>
            {(!omnexiar && b(brand, "poweredBy")).then(|| view! { <p class="text-xs leading-[1.5] text-faint">"Client portal by Omnexiar"</p> })}
        </div>
    }.into_any()
}

// ───────────── the preview (SignedPagePreview.tsx) ─────────────

fn esc(t: &str) -> String { t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;") }
fn col(c: &Value) -> Option<String> {
    let c = c.as_str()?;
    (c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|x| x.is_ascii_hexdigit())).then(|| c.to_string())
}
fn font(f: &str) -> &'static str {
    const SANS: &str = "font-family:Helvetica, Arial, 'Liberation Sans', sans-serif";
    match f {
        "b" => "font-family:Helvetica, Arial, 'Liberation Sans', sans-serif;font-weight:700",
        "i" => "font-family:Helvetica, Arial, 'Liberation Sans', sans-serif;font-style:italic",
        "bi" => "font-family:Helvetica, Arial, 'Liberation Sans', sans-serif;font-weight:700;font-style:italic",
        "m" => "font-family:Courier, 'Courier New', 'Liberation Mono', monospace",
        "or" => "font-family:Outfit, sans-serif;font-weight:400",
        "om" => "font-family:Outfit, sans-serif;font-weight:500",
        "os" => "font-family:Outfit, sans-serif;font-weight:600",
        "ob" => "font-family:Outfit, sans-serif;font-weight:700",
        _ => SANS,
    }
}
fn n(v: &Value, k: &str) -> f64 { v[k].as_f64().unwrap_or(0.0) }

/// One recorded page replayed as SVG: the same coordinates, line breaks and images as the PDF that gets sealed.
/// Text is escaped; images are only ever data:image/png URLs made by the server.
fn page_svg(layout: &Value, index: usize, label: &str) -> String {
    let (w, h) = (n(layout, "W"), n(layout, "H"));
    let page = &layout["pages"][index];
    let mut out = format!(r##"<svg viewBox="0 0 {w} {h}" role="img" aria-label="{}" class="w-full h-auto" xmlns="http://www.w3.org/2000/svg"><rect x="0" y="0" width="{w}" height="{h}" fill="#ffffff"/>"##, esc(label));
    if b(page, "letterhead") {
        out += &format!(r##"<g aria-hidden="true"><rect x="6" y="6" width="{}" height="{}" fill="none" stroke="#b8c4d6" stroke-dasharray="4 4" stroke-width="0.8"/><text x="{}" y="60" text-anchor="middle" font-size="8" fill="#6b7a90" style="{}">Your page template is drawn behind this page in the PDF</text></g>"##, w - 12.0, h - 12.0, w / 2.0, font("r"));
    }
    for o in page["ops"].as_array().into_iter().flatten() {
        match o["k"].as_str() {
            Some("t") => out += &format!(r#"<text x="{}" y="{}" font-size="{}" fill="{}" style="white-space:pre;{}">{}</text>"#,
                n(o, "x"), h - n(o, "y"), n(o, "s"), col(&o["c"]).unwrap_or_default(), font(o["f"].as_str().unwrap_or("r")), esc(o["v"].as_str().unwrap_or(""))),
            Some("l") => out += &format!(r#"<line x1="{}" y1="{}" x2="{}" y2="{}" stroke="{}" stroke-width="{}"/>"#,
                n(o, "x1"), h - n(o, "y1"), n(o, "x2"), h - n(o, "y2"), col(&o["c"]).unwrap_or_default(), n(o, "w")),
            Some("r") => {
                let stroke = col(&o["stroke"]).map(|c| format!(r#" stroke="{c}" stroke-width="{}""#, o["sw"].as_f64().unwrap_or(1.0))).unwrap_or_default();
                out += &format!(r#"<rect x="{}" y="{}" width="{}" height="{}" fill="{}"{stroke}/>"#, n(o, "x"), h - n(o, "y") - n(o, "h"), n(o, "w"), n(o, "h"), col(&o["fill"]).unwrap_or_else(|| "none".into()));
            }
            Some("i") => {
                let src = o["src"].as_str().unwrap_or("");
                if let Some(b64) = src.strip_prefix("data:image/png;base64,") {
                    if b64.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'+' || c == b'/' || c == b'=') {
                        out += &format!(r#"<image href="{src}" x="{}" y="{}" width="{}" height="{}" preserveAspectRatio="none"/>"#, n(o, "x"), h - n(o, "y") - n(o, "h"), n(o, "w"), n(o, "h"));
                    }
                }
            }
            _ => {}
        }
    }
    out + "</svg>"
}

/// Page on which this signer's "Signing now" block sits (1-based).
fn signing_page_number(l: &Value) -> u64 {
    let first = l["firstPage"].as_u64().unwrap_or(1);
    let pages = l["pages"].as_array().map(|p| p.len()).unwrap_or(1) as u64;
    first + l["blocks"].as_array().and_then(|bl| bl.iter().find(|x| b(x, "current"))).and_then(|x| x["page"].as_u64()).unwrap_or(pages.saturating_sub(1))
}

// ───────────── the page body and the signing panel ─────────────

#[component]
fn DesktopSign(d: Value, token: String, reload: Callback<()>) -> impl IntoView {
    let preview = RwSignal::new(None::<Value>);
    let title = s(&d, "title");
    let hash = s(&d, "documentHash");
    let blocks = d["blocks"].as_array().cloned().unwrap_or_default();
    let (t2, title2, hash2) = (token.clone(), title.clone(), hash.clone());
    view! {
        <div class="space-y-6">
            <div class="flex flex-col items-start gap-1.5">
                <p class="text-xs leading-[1.5] text-muted">{s(&d, "sentLine")}</p>
                <h1 class="h1">{title.clone()}</h1>
                {move || if preview.with(|p| p.is_some()) {
                    view! { <p class="text-sm leading-[1.5] font-semibold text-brand-text">"Preview — this is exactly what will be sealed and emailed to everyone."</p> }.into_any()
                } else {
                    view! { <a href="#sign-panel" rel="external" class="text-sm leading-[1.5] font-semibold text-brand-text hover:underline">"Finished reading? Sign now ↓"</a> }.into_any()
                }}
            </div>
            {move || match preview.get() {
                Some(p) => {
                    let l = p["layout"].clone();
                    let count = l["pages"].as_array().map(|x| x.len()).unwrap_or(0);
                    let (first, total) = (l["firstPage"].as_u64().unwrap_or(1), l["pageCount"].as_u64().unwrap_or(1));
                    view! {
                        <section aria-label="Preview of the signed contract" class="rounded-xl border border-hover bg-surface-2 px-6 py-8 flex flex-col items-center gap-3">
                            {(0..count).map(|i| {
                                let label = format!("Page {} of {total}", first + i as u64);
                                view! {
                                    <figure class="w-full max-w-[544px] flex flex-col items-center gap-3">
                                        <div class="w-full shadow-lg" inner_html=page_svg(&l, i, &label) />
                                        <figcaption class="text-xs leading-[1.5] text-muted">{format!("{label} · {title2}")}</figcaption>
                                    </figure>
                                }
                            }).collect_view()}
                            <a href=format!("/api/sign/{t2}/preview") target="_blank" rel="noopener noreferrer" class="btn-ghost btn-sm text-brand-text">
                                <Svg html=lucide(EXTERNAL, "size-4") />"Open the whole document as PDF"
                            </a>
                        </section>
                    }.into_any()
                }
                None => view! { <article class="card p-6 md:p-8">{crate::contracts::document_body(blocks.clone())}</article> }.into_any(),
            }}
            <section id="sign-panel" class="scroll-mt-6">
                <SigningPanel token=token.clone() signer_name=s(&d, "signerName") signer_email=s(&d, "signerEmail")
                    authenticated=b(&d, "authenticated") document_hash=hash.clone() preview=preview reload=reload />
            </section>
            <details class="text-xs leading-[1.5] text-faint">
                <summary class="cursor-pointer select-none hover:text-muted">"Verify this document"</summary>
                <p class="mt-2 break-all max-w-[560px]">{format!("Document SHA-256: {hash2}. The signed PDF carries a digital seal you can check at ")}
                    <a href="/verify" class="underline hover:text-muted">"/verify"</a>"."</p>
            </details>
        </div>
    }
}

/// typedSignaturePng(): the typed name drawn as a signature image.
fn typed_png(name: &str) -> Option<String> {
    let c: HtmlCanvasElement = document().create_element("canvas").ok()?.unchecked_into();
    c.set_width(900);
    c.set_height(220);
    let ctx = ctx2d(&c)?;
    ctx.set_fill_style_str(INK);
    ctx.set_font(&format!("italic 600 84px {SCRIPT}"));
    ctx.set_text_baseline("middle");
    ctx.fill_text_with_max_width(name, 30.0, 115.0, 840.0).ok()?;
    c.to_data_url_with_type("image/png").ok()
}

fn ctx2d(c: &HtmlCanvasElement) -> Option<CanvasRenderingContext2d> {
    c.get_context("2d").ok()??.dyn_into().ok()
}

fn new_canvas(w: u32, h: u32) -> Option<HtmlCanvasElement> {
    let c: HtmlCanvasElement = document().create_element("canvas").ok()?.unchecked_into();
    c.set_width(w);
    c.set_height(h);
    Some(c)
}

type Strokes = StoredValue<Vec<Vec<(f64, f64)>>>;

fn stroke_style(ctx: &CanvasRenderingContext2d) {
    ctx.set_stroke_style_str(INK);
    ctx.set_line_width(2.2);
    ctx.set_line_cap("round");
    ctx.set_line_join("round");
}

/// Sizes the drawing area for the screen's pixel ratio and draws the strokes kept so far.
fn setup_canvas(c: &HtmlCanvasElement, strokes: Strokes) {
    let ratio = window().device_pixel_ratio().max(1.0);
    c.set_width((c.offset_width() as f64 * ratio) as u32);
    c.set_height((c.offset_height() as f64 * ratio) as u32);
    let Some(ctx) = ctx2d(c) else { return };
    let _ = ctx.scale(ratio, ratio);
    stroke_style(&ctx);
    strokes.with_value(|all| for st in all {
        if let Some(&(x, y)) = st.first() {
            ctx.begin_path();
            ctx.move_to(x, y);
            for &(x, y) in st { ctx.line_to(x, y); }
            if st.len() == 1 { ctx.line_to(x, y); }
            ctx.stroke();
        }
    });
}

/// signature-upload.ts: a photo or scan becomes a clean transparent PNG in the browser (paper removed, cropped,
/// resized), so the original photo and its EXIF / location data never leave the device. The server cleans it again.
fn process_upload(img: &HtmlImageElement) -> Result<String, String> {
    let fail = || "That image couldn’t be opened. Try another photo.".to_string();
    let (nw, nh) = (img.natural_width().max(1) as f64, img.natural_height().max(1) as f64);
    let k = (1600.0 / nw.max(nh)).min(1.0);
    let (w, h) = (((nw * k).round() as u32).max(1), ((nh * k).round() as u32).max(1));
    let paper = new_canvas(w, h).ok_or_else(fail)?;
    let pctx = ctx2d(&paper).ok_or_else(fail)?;
    pctx.set_fill_style_str("#fff");
    pctx.fill_rect(0.0, 0.0, w as f64, h as f64);
    pctx.draw_image_with_html_image_element_and_dw_and_dh(img, 0.0, 0.0, w as f64, h as f64).map_err(|_| fail())?;
    // A transparent PNG keeps its cut-out: read it without the white backdrop.
    let raw = new_canvas(w, h).ok_or_else(fail)?;
    let rctx = ctx2d(&raw).ok_or_else(fail)?;
    rctx.draw_image_with_html_image_element_and_dw_and_dh(img, 0.0, 0.0, w as f64, h as f64).map_err(|_| fail())?;
    let raw_data = rctx.get_image_data(0.0, 0.0, w as f64, h as f64).map_err(|_| fail())?.data().0;
    let transparent = raw_data.chunks_exact(4).filter(|p| p[3] == 0).count();
    let data = if transparent as f64 >= (w * h) as f64 * 0.1 { raw_data } else { pctx.get_image_data(0.0, 0.0, w as f64, h as f64).map_err(|_| fail())?.data().0 };
    let r = clean_signature(&Rgba { data, width: w as usize, height: h as usize })?;
    let crop = new_canvas(r.width as u32, r.height as u32).ok_or_else(fail)?;
    let id = web_sys::ImageData::new_with_u8_clamped_array_and_sh(Clamped(&r.data), r.width as u32, r.height as u32).map_err(|_| fail())?;
    ctx2d(&crop).ok_or_else(fail)?.put_image_data(&id, 0.0, 0.0).map_err(|_| fail())?;
    let k = (1200.0 / r.width as f64).min(400.0 / r.height as f64).min(1.0);
    let out = new_canvas(((r.width as f64 * k).round() as u32).max(1), ((r.height as f64 * k).round() as u32).max(1)).ok_or_else(fail)?;
    let octx = ctx2d(&out).ok_or_else(fail)?;
    octx.draw_image_with_html_canvas_element_and_dw_and_dh(&crop, 0.0, 0.0, out.width() as f64, out.height() as f64).map_err(|_| fail())?;
    out.to_data_url_with_type("image/png").map_err(|_| fail())
}

fn format_size(n: f64) -> String {
    if n < 1024.0 * 1024.0 { format!("{} KB", (n / 1024.0).round().max(1.0)) } else { format!("{:.1} MB", n / 1_048_576.0) }
}

/// Checks the file (size, PNG or JPG by its first bytes), then decodes and cleans it; calls back with the result.
fn prepare_upload(file: web_sys::File, done: impl Fn(Result<(String, String, f64), String>) + 'static) {
    let size = file.size();
    if size > MAX_UPLOAD { return done(Err("Signature images can be up to 2 MB.".into())); }
    if size == 0.0 { return done(Err("That file is empty.".into())); }
    let name: String = file.name().chars().filter(|c| !c.is_control() && !('\u{202a}'..='\u{202e}').contains(c)).take(80).collect();
    let name = if name.is_empty() { "signature".to_string() } else { name };
    let Ok(reader) = web_sys::FileReader::new() else { return done(Err("That image couldn’t be opened. Try another photo.".into())) };
    let done = std::rc::Rc::new(done);
    let (r2, d2) = (reader.clone(), done.clone());
    let file2 = file.clone();
    let onload = Closure::once(move || {
        let head = r2.result().ok().map(|v| js_sys::Uint8Array::new(&v).to_vec()).unwrap_or_default();
        let png = head.starts_with(&[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
        let jpg = head.starts_with(&[0xff, 0xd8, 0xff]);
        if !png && !jpg { return d2(Err("Use a PNG or JPG image of your signature.".into())); }
        let Ok(url) = web_sys::Url::create_object_url_with_blob(&file2) else { return d2(Err("That image couldn’t be opened. Try another photo.".into())) };
        let Ok(img) = HtmlImageElement::new() else { return };
        let (i2, u2, d3, d4, u3) = (img.clone(), url.clone(), d2.clone(), d2.clone(), url.clone());
        let ok = Closure::once(move || {
            let _ = web_sys::Url::revoke_object_url(&u2);
            d3(process_upload(&i2).map(|data| (data, name, size)));
        });
        let err = Closure::once(move || {
            let _ = web_sys::Url::revoke_object_url(&u3);
            d4(Err("That image couldn’t be opened. Try another photo.".into()));
        });
        img.set_onload(Some(ok.as_ref().unchecked_ref()));
        img.set_onerror(Some(err.as_ref().unchecked_ref()));
        ok.forget();
        err.forget();
        img.set_src(&url);
    });
    reader.set_onload(Some(onload.as_ref().unchecked_ref()));
    onload.forget();
    if let Ok(head) = file.slice_with_i32_and_i32(0, 8) { let _ = reader.read_as_array_buffer(&head); }
}

fn check_box(checked: RwSignal<bool>, body: AnyView) -> impl IntoView {
    view! {
        <label class="flex gap-2 text-sm leading-[1.5] text-fg items-start py-3 cursor-pointer">
            <input type="checkbox" class="peer sr-only" prop:checked=move || checked.get() on:change=move |e| checked.set(event_target_checked(&e)) />
            <span class=move || format!("mt-0.5 size-4 shrink-0 rounded grid place-items-center peer-focus-visible:ring-2 peer-focus-visible:ring-focus {}", if checked.get() { "bg-brand" } else { "border border-line-strong" })>
                {move || checked.get().then(|| view! { <span class="text-xs text-white font-bold">"✓"</span> })}
            </span>
            <span class="max-w-[582px]">{body}</span>
        </label>
    }
}

#[component]
fn SigningPanel(token: String, signer_name: String, signer_email: String, authenticated: bool, document_hash: String,
    preview: RwSignal<Option<Value>>, reload: Callback<()>) -> impl IntoView {
    let token = StoredValue::new(token);
    let hash = StoredValue::new(document_hash);
    let authed = RwSignal::new(authenticated);
    let otp_sent = RwSignal::new(false);
    let dev_code = RwSignal::new(None::<String>);
    let code = RwSignal::new(String::new());
    let expired = RwSignal::new(false);
    let mode = RwSignal::new("DRAWN");
    let typed = RwSignal::new(signer_name.clone());
    let upload = RwSignal::new(None::<(String, String, f64)>);
    let consent = RwSignal::new(false);
    let intent = RwSignal::new(false);
    let disclosure = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let pending = RwSignal::new(false);
    let declining = RwSignal::new(false);
    let strokes: Strokes = StoredValue::new(vec![]);
    let drawing = StoredValue::new(false);
    let canvas = NodeRef::<leptos::html::Canvas>::new();
    let file = NodeRef::<leptos::html::Input>::new();
    let step = Memo::new(move |_| if !authed.get() { 2u8 } else if preview.with(|p| p.is_some()) { 4 } else { 3 });
    let first_name = StoredValue::new(signer_name.split(' ').next().unwrap_or("").to_string());
    let name2 = StoredValue::new(signer_name.clone());
    let email2 = StoredValue::new(signer_email.clone());

    // Record the view from the browser (POST), which also picks up a signed-in workspace session.
    spawn_local(async move {
        if let Ok(v) = api::post::<Value, _>(&format!("/api/sign/{}/view", token.get_value()), &json!({})).await {
            if b(&v, "authenticated") { authed.try_set(true); }
        }
    });

    Effect::new(move |_| {
        if step.get() == 3 && mode.get() == "DRAWN" {
            if let Some(c) = canvas.get() { setup_canvas(&c, strokes); }
        }
    });

    let post = move |path: &'static str, body: Value, then: Box<dyn Fn(Value)>| {
        pending.set(true);
        error.set(None);
        spawn_local(async move {
            let r = api::post::<Value, _>(&format!("/api/sign/{}/{path}", token.get_value()), &body).await;
            pending.try_set(false);
            match r { Ok(v) => then(v), Err(e) => { error.try_set(Some(e.error)); } }
        });
    };
    let send_code = move || post("otp", json!({}), Box::new(move |v| { otp_sent.set(true); expired.set(false); code.set(String::new()); dev_code.set(v["devCode"].as_str().map(String::from)); }));

    let point = move |e: &web_sys::PointerEvent| (e.offset_x() as f64, e.offset_y() as f64);
    let draw_to = move |x: f64, y: f64| {
        let Some(c) = canvas.get_untracked() else { return };
        let Some(ctx) = ctx2d(&c) else { return };
        strokes.update_value(|all| if let Some(st) = all.last_mut() {
            let (px, py) = *st.last().unwrap_or(&(x, y));
            ctx.begin_path();
            ctx.move_to(px, py);
            ctx.line_to(x, y);
            ctx.stroke();
            st.push((x, y));
        });
    };

    let pick = move |f: Option<web_sys::File>| {
        let Some(f) = f else { return };
        error.set(None);
        prepare_upload(f, move |r| match r { Ok(u) => { upload.try_set(Some(u)); } Err(e) => { error.try_set(Some(e)); } });
        if let Some(i) = file.get_untracked() { i.set_value(""); }
    };

    let to_preview = move || {
        error.set(None);
        let m = mode.get_untracked();
        let data = match m {
            "DRAWN" => {
                if strokes.with_value(|s| s.is_empty()) { return error.set(Some("Please draw your signature.".into())); }
                canvas.get_untracked().and_then(|c| c.to_data_url_with_type("image/png").ok())
            }
            "TYPED" => {
                if typed.get_untracked().trim().chars().count() < 2 { return error.set(Some("Please type your full name.".into())); }
                typed_png(&typed.get_untracked())
            }
            _ => match upload.get_untracked() { Some(u) => Some(u.0), None => return error.set(Some("Please upload an image of your signature.".into())) },
        };
        let Some(data) = data else { return error.set(Some("Couldn’t build the preview. Try again.".into())) };
        post("preview", json!({ "signatureType": m, "signatureData": data, "documentHash": hash.get_value() }), Box::new(move |v| {
            if v["layout"].is_object() && v["previewHash"].is_string() {
                preview.set(Some(json!({ "layout": v["layout"], "previewHash": v["previewHash"] })));
                window().scroll_to_with_x_and_y(0.0, 0.0);
            } else { error.set(Some("Couldn’t build the preview. Try again.".into())); }
        }));
    };

    let sign = move || {
        let Some(p) = preview.get_untracked() else { return };
        post("sign", json!({ "consent": consent.get_untracked(), "intent": intent.get_untracked(), "documentHash": hash.get_value(), "previewHash": p["previewHash"] }),
            Box::new(move |_| reload.run(())));
    };

    let steps = move || {
        let st = step.get();
        view! {
            <div class="flex flex-col gap-1.5">
                <div class="flex gap-1.5" aria-hidden="true">
                    {(1..=4u8).map(|n| view! { <span class=format!("h-1 flex-1 rounded-[2px] {}", if n <= st { "bg-brand" } else { "bg-line" }) /> }).collect_view()}
                </div>
                <p class="text-xs leading-[1.5] text-faint">{format!("Step {st} of 4 · {}", match st { 2 => "about 2 minutes left", 3 => "about a minute left", _ => "last step" })}</p>
            </div>
            <ol class="flex flex-wrap items-center gap-x-6 gap-y-2 text-sm leading-[1.5]" aria-label="Signing steps">
                {["Read", "Verify identity", "Sign", "Preview"].into_iter().enumerate().map(|(i, label)| {
                    let n = i as u8 + 1;
                    let (done, current) = (n < st, n == st);
                    view! {
                        <li class="flex items-center gap-2" aria-current=current.then_some("step")>
                            <span class=format!("size-5 rounded-full grid place-items-center text-xs leading-[1.5] {}", if done { "bg-delivered text-ink" } else if current { "bg-brand text-white" } else { "bg-hover text-muted" })>
                                {if done { "✓".to_string() } else { n.to_string() }}
                            </span>
                            <span class=if current { "font-semibold text-fg" } else { "text-muted" }>{label}</span>
                        </li>
                    }
                }).collect_view()}
            </ol>
        }
    };
    let error_line = move || error.get().map(|e| view! { <p class="text-sm text-delayed" role="alert">{e}</p> });

    let verify_view = move || view! {
        <div class="rounded-xl border border-selected bg-surface p-6 space-y-4">
            {steps}
            <div class="flex items-center gap-2"><Svg html=lucide(lucide::SHIELD_CHECK, "size-5 text-brand-text fill-brand/40") /><h2 class="text-xl leading-[1.3] font-semibold">"Verify your identity"</h2></div>
            <p class="text-sm leading-[1.5] text-muted max-w-[582px]">{move || format!("To sign as {}, enter the one-time code we{} to {}.", name2.get_value(), if otp_sent.get() { " emailed" } else { "’ll email" }, email2.get_value())}</p>
            {move || if !otp_sent.get() {
                view! { <button class="btn-primary" disabled=move || pending.get() on:click=move |_| send_code()><Svg html=lucide(MAIL, "size-4") />"Email me a code"</button> }.into_any()
            } else {
                view! {
                    <form class="space-y-4" on:submit=move |e| {
                        e.prevent_default();
                        post("otp/verify", json!({ "code": code.get_untracked() }), Box::new(move |v| if b(&v, "expired") { expired.set(true); } else { authed.set(true); }));
                    }>
                        <div class="flex flex-wrap items-center gap-3">
                            <input class="input w-[200px] tracking-[0.3em]" inputmode="numeric" maxlength="6" autofocus aria-label="One-time code" placeholder="482917"
                                prop:value=move || code.get() on:input=move |e| code.set(event_target_value(&e).chars().filter(|c| c.is_ascii_digit()).take(6).collect()) />
                            <button class="btn-primary" disabled=move || pending.get() || code.get().len() != 6>"Verify"</button>
                            <button type="button" class="btn-ghost text-brand-text" disabled=move || pending.get() on:click=move |_| send_code()>"Resend code"</button>
                        </div>
                        <p class="text-xs leading-[1.5] text-faint">"Code sent · expires in 10 minutes"</p>
                        {move || dev_code.get().map(|c| view! { <p class="text-xs rounded-lg bg-warning-bg p-2">"Dev mode (email isn’t set up on this server): your code is "<b class="font-mono">{c}</b></p> })}
                    </form>
                }.into_any()
            }}
            {move || expired.get().then(|| view! {
                <div role="status" class="flex items-center gap-3 rounded-lg px-3.5 py-3 bg-surface-2">
                    <Svg html=lucide(lucide::CLOCK, "size-[18px] shrink-0 text-warning") />
                    <div class="flex-1 min-w-0 leading-[1.5]">
                        <p class="text-sm font-semibold text-fg">"This code has expired"</p>
                        <div class="text-xs text-muted mt-0.5">{format!("Codes work for 10 minutes. We’ll send a new one to {}.", email2.get_value())}</div>
                    </div>
                    <div class="flex items-center gap-3 shrink-0"><button class="btn-primary btn-sm" disabled=move || pending.get() on:click=move |_| send_code()>"Send a new code"</button></div>
                </div>
            })}
            {error_line}
        </div>
    };

    let preview_view = move || view! {
        <div class="rounded-xl border border-selected bg-surface p-6 space-y-4">
            {steps}
            <h2 class="text-xl leading-[1.3] font-semibold">"Check your signed contract"</h2>
            <p class="text-sm leading-[1.5] text-muted">{move || format!("Your signature appears on page {}, next to your name and today’s date. Nothing is signed until you press Sign contract.",
                preview.with(|p| p.as_ref().map(|p| signing_page_number(&p["layout"])).unwrap_or(1)))}</p>
            {error_line}
            <div class="flex flex-col sm:flex-row gap-3">
                <button class="btn-secondary sm:w-[160px] whitespace-nowrap" disabled=move || pending.get() on:click=move |_| { error.set(None); preview.set(None); }>"Change signature"</button>
                <button class="btn-primary flex-1" disabled=move || pending.get() on:click=move |_| sign()>{move || if pending.get() { "Signing…" } else { "Sign contract" }}</button>
            </div>
        </div>
    };

    let tab = move |m: &'static str, icon: &'static str, label: &'static str| view! {
        <button role="tab" aria-selected=move || (mode.get() == m).to_string() on:click=move |_| { mode.set(m); error.set(None); }
            class=move || format!("seg-item flex-1 gap-2 {}", if mode.get() == m { "seg-on" } else { "" })>
            <Svg html=lucide(icon, "size-4") />{label}
        </button>
    };

    let sign_view = move || {
        let first = first_name.get_value();
        view! {
            <div class="rounded-xl border border-selected bg-surface p-6 space-y-4">
                {steps}
                <h2 class="text-xl leading-[1.3] font-semibold">{format!("Add your signature, {first}")}</h2>
                <div class="seg" role="tablist" aria-label="How to sign">{tab("DRAWN", PEN_LINE, "Draw")}{tab("TYPED", TYPE, "Type")}{tab("UPLOADED", UPLOAD, "Upload")}</div>
                {move || match mode.get() {
                    "DRAWN" => view! {
                        <div>
                            <div class="relative">
                                <canvas node_ref=canvas aria-label="Signature drawing area" class="w-full h-[180px] rounded-lg bg-white touch-none"
                                    on:pointerdown=move |e| {
                                        let (x, y) = point(&e);
                                        if let Some(t) = e.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) { let _ = t.set_pointer_capture(e.pointer_id()); }
                                        drawing.set_value(true);
                                        strokes.update_value(|all| all.push(vec![(x, y)]));
                                        draw_to(x, y);
                                    }
                                    on:pointermove=move |e| if drawing.get_value() { let (x, y) = point(&e); draw_to(x, y); }
                                    on:pointerup=move |_| drawing.set_value(false)
                                    on:pointercancel=move |_| drawing.set_value(false) />
                                <span aria-hidden="true" class="pointer-events-none absolute left-1/4 right-1/4 bottom-10 border-t border-dashed border-ink/30" />
                            </div>
                            <div class="flex items-center justify-between gap-3 mt-4">
                                <p class="text-xs leading-[1.5] text-muted">"Draw your signature above with a mouse, trackpad or finger."</p>
                                <button type="button" class="btn-ghost btn-sm text-brand-text" on:click=move |_| {
                                    strokes.set_value(vec![]);
                                    if let Some(c) = canvas.get_untracked() { if let Some(ctx) = ctx2d(&c) { ctx.clear_rect(0.0, 0.0, c.width() as f64, c.height() as f64); } }
                                }>"Clear"</button>
                            </div>
                        </div>
                    }.into_any(),
                    "TYPED" => view! {
                        <div>
                            <input class="input" aria-label="Type your full name" prop:value=move || typed.get() on:input=move |e| typed.set(event_target_value(&e)) />
                            <p class="mt-2 h-[120px] grid place-items-center rounded-lg bg-white text-4xl text-ink" style=format!("font-family:{SCRIPT}")>{move || typed.get()}</p>
                        </div>
                    }.into_any(),
                    _ => view! {
                        <div class="flex flex-col gap-4">
                            <input node_ref=file type="file" accept="image/png,image/jpeg" class="sr-only" aria-label="Upload an image of your signature"
                                on:change=move |e| { let i: web_sys::HtmlInputElement = event_target(&e); pick(i.files().and_then(|f| f.get(0))); } />
                            {move || match upload.get() {
                                Some((src, _, _)) => view! {
                                    <div class="h-[180px] rounded-lg bg-white grid place-items-center p-4">
                                        <img src=src alt="Your uploaded signature" class="max-h-full max-w-[60%] object-contain" />
                                    </div>
                                }.into_any(),
                                None => view! {
                                    <button type="button" on:click=move |_| if let Some(i) = file.get_untracked() { i.click(); }
                                        on:dragover=move |e: web_sys::DragEvent| e.prevent_default()
                                        on:drop=move |e: web_sys::DragEvent| { e.prevent_default(); pick(e.data_transfer().and_then(|d| d.files()).and_then(|f| f.get(0))); }
                                        class="h-[180px] rounded-lg bg-white text-ink grid place-items-center text-sm font-medium hover:bg-white/90 focus-visible:ring-2 focus-visible:ring-focus">
                                        <span class="flex flex-col items-center gap-2"><Svg html=lucide(UPLOAD, "size-5") />"Choose an image or drop it here"</span>
                                    </button>
                                }.into_any(),
                            }}
                            {move || upload.get().map(|(_, name, size)| view! {
                                <div class="flex flex-wrap items-center justify-between gap-3">
                                    <p class="text-xs leading-[1.5] text-muted">{format!("{name} · {} · background removed and cropped automatically", format_size(size))}</p>
                                    <div class="flex gap-2">
                                        <button type="button" class="btn-secondary btn-sm" on:click=move |_| if let Some(i) = file.get_untracked() { i.click(); }>"Replace"</button>
                                        <button type="button" class="btn-secondary btn-sm" on:click=move |_| upload.set(None)>"Remove"</button>
                                    </div>
                                </div>
                            })}
                            <p class="text-xs leading-[1.5] text-muted">"PNG or JPG, up to 2 MB. Use a photo or scan of your signature on white paper."</p>
                        </div>
                    }.into_any(),
                }}
                {check_box(consent, view! {
                    "I agree to use electronic records and signatures ("
                    <button type="button" aria-expanded=move || disclosure.get().to_string() class="text-brand-text hover:underline"
                        on:click=move |e| { e.prevent_default(); disclosure.update(|v| *v = !*v); }>"electronic signature disclosure"</button>
                    ")."
                }.into_any())}
                {move || disclosure.get().then(|| view! {
                    <div class="text-xs text-muted bg-surface-2 rounded-md p-3 space-y-1 max-h-48 overflow-y-auto">
                        <p><b>"Electronic Record and Signature Disclosure."</b>" By ticking the box you agree to receive this document and sign it electronically. Your electronic signature has the same legal effect as a handwritten signature under the UK Electronic Communications Act 2000, EU eIDAS Regulation (EU) No 910/2014 and the US ESIGN Act / UETA."</p>
                        <p>"You may ask for a paper copy, or withdraw consent before signing, by contacting the sender. Withdrawing consent after signing doesn't affect signatures already given."</p>
                        <p>"You need a modern web browser and the ability to open PDF files. A sealed copy of the completed document will be emailed to you, and you can keep it for your records."</p>
                        <p>"We record your IP address, browser, the time of each step and a cryptographic fingerprint of the document as evidence of your signature."</p>
                    </div>
                })}
                {check_box(intent, view! { "I intend to sign this document and be legally bound by it." }.into_any())}
                {error_line}
                <button class="btn-primary w-full" disabled=move || pending.get() || !consent.get() || !intent.get() on:click=move |_| to_preview()>
                    {move || if pending.get() { "Preparing preview…" } else { "Preview before signing" }}
                </button>
                {move || (!consent.get() || !intent.get()).then(|| view! { <p class="text-xs text-faint text-center">"Tick both boxes above to continue. Nothing is signed until you confirm on the next step."</p> })}
                <button class="btn-ghost btn-sm w-full text-delayed" disabled=move || pending.get() on:click=move |_| declining.set(true)>"Decline to sign"</button>
            </div>
        }
    };

    view! {
        {move || match step.get() { 2 => verify_view().into_any(), 4 => preview_view().into_any(), _ => sign_view().into_any() }}
        {move || declining.get().then(|| view! {
            <Prompt title="Decline to sign?" body="The sender is notified and the contract is closed for everyone. Tell them why." placeholder="Reason for declining"
                confirm_label="Decline" danger=true on_cancel=Callback::new(move |_| declining.set(false))
                on_confirm=Callback::new(move |reason: String| {
                    declining.set(false);
                    post("decline", json!({ "reason": reason }), Box::new(move |_| reload.run(())));
                }) />
        })}
    }
}
