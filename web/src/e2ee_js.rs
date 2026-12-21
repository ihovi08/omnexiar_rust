//! Browser plumbing for end-to-end encryption, with no extra crates: JS promises as Rust futures, WebCrypto
//! (SubtleCrypto: AES-GCM, PBKDF2-SHA256, SHA-512, random bytes) and a small IndexedDB key-value store. The calls go
//! through js_sys::Reflect, so no extra web-sys features are needed.
use js_sys::{Array, Object, Promise, Reflect, Uint8Array};
use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};

pub type JsResult<T> = Result<T, JsValue>;

// ───────────── Promises as futures ─────────────

type Slot = Rc<RefCell<(Option<JsResult<JsValue>>, Option<Waker>)>>;

/// A JS promise, awaited from Rust (what wasm-bindgen-futures' JsFuture does).
pub struct Wait {
    slot: Slot,
    _ok: Closure<dyn FnMut(JsValue)>,
    _err: Closure<dyn FnMut(JsValue)>,
}

pub fn wait(p: &Promise) -> Wait {
    let slot: Slot = Rc::new(RefCell::new((None, None)));
    let done = |slot: Slot, ok: bool| {
        Closure::wrap(Box::new(move |v: JsValue| {
            let waker = {
                let mut s = slot.borrow_mut();
                s.0 = Some(if ok { Ok(v) } else { Err(v) });
                s.1.take()
            };
            if let Some(w) = waker { w.wake(); }
        }) as Box<dyn FnMut(JsValue)>)
    };
    let ok = done(slot.clone(), true);
    let err = done(slot.clone(), false);
    let _ = p.then2(&ok, &err);
    Wait { slot, _ok: ok, _err: err }
}

impl Future for Wait {
    type Output = JsResult<JsValue>;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut s = self.slot.borrow_mut();
        match s.0.take() {
            Some(r) => Poll::Ready(r),
            None => { s.1 = Some(cx.waker().clone()); Poll::Pending }
        }
    }
}

/// Waits `ms` milliseconds.
pub async fn sleep(ms: i32) {
    let p = Promise::new(&mut |resolve, _| {
        if let Some(w) = web_sys::window() { let _ = w.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms); }
    });
    let _ = wait(&p).await;
}

// ───────────── Reflect helpers ─────────────

pub fn get(o: &JsValue, k: &str) -> JsResult<JsValue> { Reflect::get(o, &JsValue::from_str(k)) }
pub fn set(o: &JsValue, k: &str, v: &JsValue) { let _ = Reflect::set(o, &JsValue::from_str(k), v); }
pub fn call(o: &JsValue, method: &str, args: &[&JsValue]) -> JsResult<JsValue> {
    let f: js_sys::Function = get(o, method)?.dyn_into()?;
    let a = Array::new();
    for x in args { a.push(x); }
    f.apply(o, &a)
}
pub fn obj(pairs: &[(&str, &JsValue)]) -> Object {
    let o = Object::new();
    for (k, v) in pairs { set(&o, k, v); }
    o
}
fn strs(list: &[&str]) -> JsValue {
    let a = Array::new();
    for s in list { a.push(&JsValue::from_str(s)); }
    a.into()
}
pub fn bytes(v: &[u8]) -> JsValue { Uint8Array::from(v).into() }
pub fn to_vec(v: &JsValue) -> Vec<u8> { Uint8Array::new(v).to_vec() }
fn global() -> JsValue { js_sys::global().into() }
/// A readable message for an error thrown by the browser.
pub fn err_text(e: &JsValue) -> String {
    e.as_string().or_else(|| get(e, "message").ok().and_then(|m| m.as_string())).unwrap_or_else(|| "unknown error".into())
}

// ───────────── WebCrypto ─────────────

fn crypto() -> JsResult<JsValue> { get(&global(), "crypto") }
fn subtle() -> JsResult<JsValue> {
    let s = get(&crypto()?, "subtle")?;
    if s.is_undefined() || s.is_null() { return Err("This browser can't encrypt here (WebCrypto needs HTTPS).".into()); }
    Ok(s)
}
async fn sub(method: &str, args: &[&JsValue]) -> JsResult<JsValue> {
    let p: Promise = call(&subtle()?, method, args)?.dyn_into()?;
    wait(&p).await
}

/// Random bytes from the browser's CSPRNG.
pub fn random(n: usize) -> Vec<u8> {
    let a = Uint8Array::new_with_length(n as u32);
    if let Ok(c) = crypto() { let _ = call(&c, "getRandomValues", &[&a]); }
    a.to_vec()
}

fn aes_algo() -> Object { obj(&[("name", &"AES-GCM".into()), ("length", &256.into())]) }

/// A new AES-256-GCM key that can never leave the browser (non-extractable): the local wrapping key.
pub async fn aes_new_local() -> JsResult<JsValue> {
    sub("generateKey", &[&aes_algo(), &false.into(), &strs(&["encrypt", "decrypt"])]).await
}

/// Imports 32 raw bytes as a non-extractable AES-GCM key.
pub async fn aes_import(raw: &[u8]) -> JsResult<JsValue> {
    sub("importKey", &[&"raw".into(), &bytes(raw), &obj(&[("name", &"AES-GCM".into())]), &false.into(), &strs(&["encrypt", "decrypt"])]).await
}

/// AES-GCM with a fresh 12-byte nonce: returns nonce ‖ ciphertext.
pub async fn aes_seal(key: &JsValue, data: &[u8]) -> JsResult<Vec<u8>> {
    let iv = random(12);
    let ct = sub("encrypt", &[&obj(&[("name", &"AES-GCM".into()), ("iv", &bytes(&iv))]), key, &bytes(data)]).await?;
    let mut out = iv;
    out.extend(to_vec(&ct));
    Ok(out)
}

/// Opens nonce ‖ ciphertext from aes_seal (fails when the key is wrong or the data was changed).
pub async fn aes_open(key: &JsValue, sealed: &[u8]) -> JsResult<Vec<u8>> {
    if sealed.len() < 28 { return Err("too short".into()); }
    let pt = sub("decrypt", &[&obj(&[("name", &"AES-GCM".into()), ("iv", &bytes(&sealed[..12]))]), key, &bytes(&sealed[12..])]).await?;
    Ok(to_vec(&pt))
}

/// AES-GCM with a given nonce (files: the key and nonce travel inside the encrypted message).
pub async fn aes_encrypt_iv(key: &JsValue, iv: &[u8], data: &[u8]) -> JsResult<Vec<u8>> {
    Ok(to_vec(&sub("encrypt", &[&obj(&[("name", &"AES-GCM".into()), ("iv", &bytes(iv))]), key, &bytes(data)]).await?))
}
pub async fn aes_decrypt_iv(key: &JsValue, iv: &[u8], data: &[u8]) -> JsResult<Vec<u8>> {
    Ok(to_vec(&sub("decrypt", &[&obj(&[("name", &"AES-GCM".into()), ("iv", &bytes(iv))]), key, &bytes(data)]).await?))
}

/// PBKDF2-SHA256(passphrase, salt, iterations) → a non-extractable AES-256-GCM key.
pub async fn pbkdf2(pass: &str, salt: &[u8], iterations: u32) -> JsResult<JsValue> {
    let base = sub("importKey", &[&"raw".into(), &bytes(pass.as_bytes()), &obj(&[("name", &"PBKDF2".into())]), &false.into(), &strs(&["deriveKey"])]).await?;
    let algo = obj(&[("name", &"PBKDF2".into()), ("salt", &bytes(salt)), ("iterations", &iterations.into()), ("hash", &"SHA-256".into())]);
    sub("deriveKey", &[&algo, &base, &aes_algo(), &false.into(), &strs(&["encrypt", "decrypt"])]).await
}

pub async fn sha512(data: &[u8]) -> JsResult<Vec<u8>> { Ok(to_vec(&sub("digest", &[&"SHA-512".into(), &bytes(data)]).await?)) }

// ───────────── IndexedDB (one object store of keys → values) ─────────────

const DB_NAME: &str = "omx-e2ee";
const STORE: &str = "kv";

thread_local! { static DB: RefCell<Option<JsValue>> = const { RefCell::new(None) }; }

/// A request's result as a promise (IDBRequest → Promise).
fn request(req: JsValue) -> Promise {
    Promise::new(&mut |resolve, reject| {
        let r1 = req.clone();
        let ok = Closure::once_into_js(move |_e: JsValue| { let _ = resolve.call1(&JsValue::NULL, &get(&r1, "result").unwrap_or(JsValue::UNDEFINED)); });
        let r2 = req.clone();
        let bad = Closure::once_into_js(move |_e: JsValue| { let _ = reject.call1(&JsValue::NULL, &get(&r2, "error").unwrap_or(JsValue::UNDEFINED)); });
        set(&req, "onsuccess", &ok);
        set(&req, "onerror", &bad);
    })
}

async fn db() -> JsResult<JsValue> {
    if let Some(d) = DB.with_borrow(|d| d.clone()) { return Ok(d); }
    let idb = get(&global(), "indexedDB")?;
    if idb.is_undefined() || idb.is_null() { return Err("This browser can't store encryption keys (IndexedDB is off).".into()); }
    let req = call(&idb, "open", &[&DB_NAME.into(), &1.into()])?;
    let r = req.clone();
    let upgrade = Closure::once_into_js(move |_e: JsValue| {
        if let Ok(d) = get(&r, "result") { let _ = call(&d, "createObjectStore", &[&STORE.into()]); }
    });
    set(&req, "onupgradeneeded", &upgrade);
    let d = wait(&request(req)).await?;
    DB.with_borrow_mut(|x| *x = Some(d.clone()));
    Ok(d)
}

async fn store(mode: &str) -> JsResult<JsValue> {
    let d = db().await?;
    let tx = call(&d, "transaction", &[&STORE.into(), &mode.into()])?;
    call(&tx, "objectStore", &[&STORE.into()])
}

pub async fn idb_get(key: &str) -> JsResult<JsValue> {
    let s = store("readonly").await?;
    wait(&request(call(&s, "get", &[&key.into()])?)).await
}
pub async fn idb_put(key: &str, value: &JsValue) -> JsResult<()> {
    let s = store("readwrite").await?;
    wait(&request(call(&s, "put", &[value, &key.into()])?)).await.map(|_| ())
}
pub async fn idb_del(key: &str) -> JsResult<()> {
    let s = store("readwrite").await?;
    wait(&request(call(&s, "delete", &[&key.into()])?)).await.map(|_| ())
}

// ───────────── Blobs and files ─────────────

fn parts(data: &[u8]) -> Array {
    let p = Array::new();
    p.push(&bytes(data));
    p
}

/// An object URL for decrypted bytes (shown in <img>, <audio> or a download link).
pub fn blob_url(data: &[u8], mime: &str) -> JsResult<String> {
    let ctor: js_sys::Function = get(&global(), "Blob")?.dyn_into()?;
    let args = Array::new();
    args.push(&parts(data));
    args.push(&obj(&[("type", &mime.into())]));
    let blob: web_sys::Blob = Reflect::construct(&ctor, &args)?.dyn_into()?;
    web_sys::Url::create_object_url_with_blob(&blob)
}

/// A File made of bytes (the encrypted copy that gets uploaded).
pub fn file_from(data: &[u8], name: &str, mime: &str) -> JsResult<web_sys::File> {
    let ctor: js_sys::Function = get(&global(), "File")?.dyn_into()?;
    let args = Array::new();
    args.push(&parts(data));
    args.push(&name.into());
    args.push(&obj(&[("type", &mime.into())]));
    Reflect::construct(&ctor, &args)?.dyn_into()
}

/// The bytes of a picked file.
pub async fn file_bytes(f: &web_sys::File) -> JsResult<Vec<u8>> {
    let p: Promise = call(f, "arrayBuffer", &[])?.dyn_into()?;
    Ok(to_vec(&wait(&p).await?))
}

/// The browser's user agent (to name the device), read without extra web-sys features.
pub fn user_agent() -> String {
    get(&global(), "navigator").and_then(|n| get(&n, "userAgent")).ok().and_then(|v| v.as_string()).unwrap_or_default()
}

/// A per-tab flag in sessionStorage (e.g. "remind me later"); false when storage is blocked.
pub fn session_flag(key: &str) -> bool {
    get(&global(), "sessionStorage").ok().and_then(|s| call(&s, "getItem", &[&key.into()]).ok()).is_some_and(|v| v.as_string().is_some())
}
pub fn set_session_flag(key: &str) {
    if let Ok(s) = get(&global(), "sessionStorage") { let _ = call(&s, "setItem", &[&key.into(), &"1".into()]); }
}
