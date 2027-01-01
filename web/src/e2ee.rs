//! End-to-end encrypted chat in the browser: the vodozemac (Olm + Megolm) engine, Matrix-style.
//!
//! - Every person has an identity account (Ed25519; it signs their devices and is what safety numbers compare).
//!   It is kept in the key backup, so restoring on a new browser keeps the same identity.
//! - Every browser is a device with its own Olm account (Curve25519 + Ed25519). The server stores the public keys,
//!   one-time keys and a fallback key; senders claim a one-time key to start an Olm session with a device.
//! - Each sender has one outbound Megolm session per chat. Its session key goes to every member device through
//!   Olm-encrypted to-device messages, before the first message that uses it. A new session starts when the chat's
//!   members change, a device disappears, after 100 messages or after 7 days. People added later only get the
//!   current session's key from its current index, so they can't read what was sent before they joined.
//! - Recovery passphrase: PBKDF2-SHA256 (600 000 iterations) → AES-256-GCM key that wraps a random backup key; the
//!   backup key encrypts {identity account, inbound Megolm sessions}. The server stores only that blob.
//! - Local storage: everything above, as one JSON record in IndexedDB, AES-GCM encrypted with a non-extractable
//!   WebCrypto key that is itself kept in IndexedDB (it can be used but never read out).
use crate::api;
use crate::e2ee_js as js;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use vodozemac::megolm::{GroupSession, InboundGroupSession, MegolmMessage, SessionConfig as MegolmConfig, SessionKey};
use vodozemac::olm::{Account, OlmMessage, Session, SessionConfig as OlmConfig};
use vodozemac::{base64_decode, base64_encode, Curve25519PublicKey, Ed25519PublicKey, Ed25519Signature};

/// PBKDF2-SHA256 iterations for the recovery passphrase (OWASP 2023+: at least 600 000).
pub const PBKDF2_ITERATIONS: u32 = 600_000;
/// A sender starts a new Megolm session after this many messages…
pub const ROTATE_MESSAGES: u32 = 100;
/// …or this long (7 days), or when the chat's members change.
pub const ROTATE_MS: f64 = 7.0 * 86_400_000.0;
const OTK_TARGET: usize = 50;
const OTK_LOW: i64 = 20;
pub const MIN_PASSPHRASE: usize = 8;

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    /// Reading this browser's keys.
    Loading,
    /// No keys anywhere yet: set a recovery passphrase.
    NeedsSetup,
    /// The person has keys (another browser, or this one was cleared): enter the passphrase to restore them.
    NeedsRestore,
    Ready,
    /// The browser can't do it (no IndexedDB or WebCrypto, e.g. a private window in some browsers).
    Unsupported(String),
}

/// An encrypted message as the server stores it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cipher {
    pub ciphertext: String,
    pub sender_key: String,
    pub device_id: String,
    pub session_id: String,
}

/// A file in an encrypted message: its real name and type, and the AES-GCM key and nonce of its bytes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FileMeta {
    pub id: String,
    pub name: String,
    pub mime: String,
    pub kind: String,
    pub size: i64,
    #[serde(default)]
    pub duration_sec: Option<i64>,
    pub key: String,
    pub iv: String,
}

/// What an encrypted message says: its chat (so the server can't move it to another chat), text and files.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Plain {
    pub v: u32,
    pub c: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub files: Vec<FileMeta>,
}

/// The result of opening one message.
#[derive(Clone, Debug, PartialEq)]
pub enum Dec {
    Ok(Plain),
    /// This browser doesn't have the key (yet): it may still arrive.
    Missing,
    /// It can't be read here: sent before this person joined, or not meant for this device.
    Unreadable,
}

// ───────────── State ─────────────

struct In { s: InboundGroupSession, sender_key: String, user: String, channel: String }
struct Out { s: GroupSession, created: f64, count: u32, users: Vec<String>, shared: Vec<String> }

struct Eng {
    user: String,
    device_id: String,
    identity: Account,
    device: Account,
    backup_key: Vec<u8>,
    /// The passphrase-wrapped backup key: { iter, salt, wkey } (reused for every backup upload).
    wrap: Value,
    /// Olm sessions per device Curve25519 key, newest first.
    olm: HashMap<String, Vec<Session>>,
    inbound: HashMap<String, In>,
    outbound: HashMap<String, Out>,
    /// Safety numbers marked as verified on this device: person → their keys when verified.
    verified: HashMap<String, String>,
}

#[derive(Serialize, Deserialize)]
struct InSaved { id: String, sender_key: String, user: String, channel: String, pickle: Value }
#[derive(Serialize, Deserialize)]
struct OutSaved { channel: String, pickle: Value, created: f64, count: u32, users: Vec<String>, shared: Vec<String> }
#[derive(Serialize, Deserialize)]
struct Saved {
    v: u32,
    user: String,
    device_id: String,
    identity: Value,
    device: Value,
    backup_key: String,
    wrap: Value,
    olm: Vec<(String, Vec<Value>)>,
    inbound: Vec<InSaved>,
    outbound: Vec<OutSaved>,
    #[serde(default)]
    verified: HashMap<String, String>,
}

fn pickle_in(i: &In) -> InSaved {
    InSaved { id: i.s.session_id(), sender_key: i.sender_key.clone(), user: i.user.clone(), channel: i.channel.clone(), pickle: serde_json::to_value(i.s.pickle()).unwrap_or(Value::Null) }
}
fn unpickle_in(x: InSaved) -> Option<(String, In)> {
    let p = serde_json::from_value(x.pickle).ok()?;
    Some((x.id, In { s: InboundGroupSession::from_pickle(p), sender_key: x.sender_key, user: x.user, channel: x.channel }))
}

impl Eng {
    fn to_saved(&self) -> Saved {
        Saved {
            v: 1,
            user: self.user.clone(),
            device_id: self.device_id.clone(),
            identity: serde_json::to_value(self.identity.pickle()).unwrap_or(Value::Null),
            device: serde_json::to_value(self.device.pickle()).unwrap_or(Value::Null),
            backup_key: base64_encode(&self.backup_key),
            wrap: self.wrap.clone(),
            olm: self.olm.iter().map(|(k, v)| (k.clone(), v.iter().map(|s| serde_json::to_value(s.pickle()).unwrap_or(Value::Null)).collect())).collect(),
            inbound: self.inbound.values().map(pickle_in).collect(),
            outbound: self.outbound.iter().map(|(c, o)| OutSaved {
                channel: c.clone(), pickle: serde_json::to_value(o.s.pickle()).unwrap_or(Value::Null), created: o.created, count: o.count, users: o.users.clone(), shared: o.shared.clone(),
            }).collect(),
            verified: self.verified.clone(),
        }
    }
    fn from_saved(s: Saved) -> Option<Self> {
        let identity = Account::from_pickle(serde_json::from_value(s.identity).ok()?);
        let device = Account::from_pickle(serde_json::from_value(s.device).ok()?);
        let mut olm = HashMap::new();
        for (k, list) in s.olm {
            let v: Vec<Session> = list.into_iter().filter_map(|p| serde_json::from_value(p).ok().map(Session::from_pickle)).collect();
            olm.insert(k, v);
        }
        let inbound = s.inbound.into_iter().filter_map(unpickle_in).collect();
        let mut outbound = HashMap::new();
        for o in s.outbound {
            if let Ok(p) = serde_json::from_value(o.pickle) {
                outbound.insert(o.channel, Out { s: GroupSession::from_pickle(p), created: o.created, count: o.count, users: o.users, shared: o.shared });
            }
        }
        Some(Eng { user: s.user, device_id: s.device_id, identity, device, backup_key: base64_decode(&s.backup_key).ok()?, wrap: s.wrap, olm, inbound, outbound, verified: s.verified })
    }
    fn curve(&self) -> String { self.device.curve25519_key().to_base64() }
    fn add_inbound(&mut self, id: String, n: In) -> bool {
        match self.inbound.get_mut(&id) {
            // Keep the copy that can read the most (the lowest first known index).
            Some(have) if have.s.first_known_index() <= n.s.first_known_index() => false,
            _ => { self.inbound.insert(id, n); true }
        }
    }
}

thread_local! {
    static ENG: RefCell<Option<Eng>> = const { RefCell::new(None) };
    static STATUS: RefCell<Status> = const { RefCell::new(Status::Loading) };
    static BOOTED: RefCell<Option<String>> = const { RefCell::new(None) };
    static LISTENERS: RefCell<Vec<Rc<dyn Fn()>>> = RefCell::new(vec![]);
    static BUSY: Cell<bool> = const { Cell::new(false) };
    /// Opened messages: message id → (ciphertext, contents).
    static PLAIN: RefCell<HashMap<String, (String, Plain)>> = RefCell::new(HashMap::new());
    /// Whether the server holds a key backup for this person (restore needs one).
    static SERVER_BACKUP: Cell<bool> = const { Cell::new(false) };
}

pub fn status() -> Status { STATUS.with_borrow(|s| s.clone()) }
pub fn ready() -> bool { status() == Status::Ready }
fn set_status(s: Status) {
    STATUS.with_borrow_mut(|x| *x = s);
    let ls: Vec<Rc<dyn Fn()>> = LISTENERS.with_borrow(|l| l.clone());
    for f in ls { f(); }
}
/// Called whenever the status or the keys change (the UI keeps a signal in step).
pub fn subscribe(f: Rc<dyn Fn()>) { LISTENERS.with_borrow_mut(|l| l.push(f)); }
fn changed() { let ls: Vec<Rc<dyn Fn()>> = LISTENERS.with_borrow(|l| l.clone()); for f in ls { f(); } }

pub fn my_user() -> Option<String> { ENG.with_borrow(|e| e.as_ref().map(|e| e.user.clone())) }
pub fn my_device() -> Option<String> { ENG.with_borrow(|e| e.as_ref().map(|e| e.device_id.clone())) }
pub fn my_identity() -> Option<String> { ENG.with_borrow(|e| e.as_ref().map(|e| e.identity.ed25519_key().to_base64())) }
/// This browser's keys have a recovery passphrase (so they are backed up on the server).
pub fn has_passphrase() -> bool { ENG.with_borrow(|e| e.as_ref().is_some_and(|e| !e.wrap.is_null())) }
/// The server has a key backup this browser could restore from.
pub fn server_backup() -> bool { SERVER_BACKUP.get() }
/// Waits (up to about 15 seconds) while this browser's keys are still loading.
pub async fn wait_ready() -> bool {
    for _ in 0..100 { if status() != Status::Loading { break; } js::sleep(150).await; }
    ready()
}

/// One change at a time (sessions ratchet; two sends at once must not both rotate).
struct Guard;
impl Drop for Guard { fn drop(&mut self) { BUSY.set(false); } }
async fn lock() -> Guard {
    while BUSY.get() { js::sleep(15).await; }
    BUSY.set(true);
    Guard
}

fn err(e: api::ApiErr) -> String { if e.error.is_empty() { "Something went wrong. Please try again.".into() } else { e.error } }
fn jerr(e: wasm_bindgen::JsValue) -> String { js::err_text(&e) }

// ───────────── This browser's copy (IndexedDB) ─────────────

async fn wrap_key() -> Result<wasm_bindgen::JsValue, String> {
    let k = js::idb_get("wrap").await.map_err(jerr)?;
    if !k.is_undefined() && !k.is_null() { return Ok(k); }
    let k = js::aes_new_local().await.map_err(jerr)?;
    js::idb_put("wrap", &k).await.map_err(jerr)?;
    Ok(k)
}

async fn save() -> Result<(), String> {
    let Some((user, text)) = ENG.with_borrow(|e| e.as_ref().map(|e| (e.user.clone(), serde_json::to_string(&e.to_saved()).unwrap_or_default()))) else { return Ok(()) };
    let key = wrap_key().await?;
    let sealed = js::aes_seal(&key, text.as_bytes()).await.map_err(jerr)?;
    js::idb_put(&format!("state:{user}"), &js::bytes(&sealed)).await.map_err(jerr)
}

async fn load_local(user: &str) -> Result<Option<Eng>, String> {
    let v = js::idb_get(&format!("state:{user}")).await.map_err(jerr)?;
    if v.is_undefined() || v.is_null() { return Ok(None); }
    let key = wrap_key().await?;
    let Ok(plain) = js::aes_open(&key, &js::to_vec(&v)).await else { return Ok(None) };
    Ok(serde_json::from_slice::<Saved>(&plain).ok().filter(|s| s.user == user).and_then(Eng::from_saved))
}

async fn forget_local(user: &str) { let _ = js::idb_del(&format!("state:{user}")).await; }

// ───────────── Server shapes ─────────────

#[derive(Deserialize)]
struct MeOut { identity: Option<String>, devices: Vec<MyDev>, backup: Option<Value> }
#[derive(Deserialize)]
struct MyDev { id: String }
#[derive(Clone, Deserialize)]
struct DevIn { id: String, curve25519: String, ed25519: String, signature: String }
#[derive(Clone, Deserialize)]
struct UserIn { identity: Option<String>, devices: Vec<DevIn> }
#[derive(Deserialize)]
struct QueryOut { users: HashMap<String, UserIn> }

/// A device whose keys were signed by its owner's identity key.
#[derive(Clone, Debug, PartialEq)]
pub struct Dev { pub id: String, pub curve: String, pub ed: String }
#[derive(Clone, Debug, PartialEq)]
pub struct UserKeys { pub identity: Option<String>, pub devices: Vec<Dev> }
impl UserKeys {
    /// What "verified" is checked against: the identity key and every device (a new device unverifies).
    pub fn fingerprint(&self) -> String {
        let mut c: Vec<&str> = self.devices.iter().map(|d| d.curve.as_str()).collect();
        c.sort();
        format!("{}|{}", self.identity.as_deref().unwrap_or(""), c.join(","))
    }
}

fn device_msg(user: &str, dev: &str, curve: &str, ed: &str) -> String { format!("omx-e2ee-device-v1|{user}|{dev}|{curve}|{ed}") }
fn otk_msg(dev: &str, key_id: &str, key: &str) -> String { format!("omx-e2ee-otk-v1|{dev}|{key_id}|{key}") }
fn verify(ed: &str, msg: &str, sig: &str) -> bool {
    match (Ed25519PublicKey::from_base64(ed), Ed25519Signature::from_base64(sig)) {
        (Ok(k), Ok(s)) => k.verify(msg.as_bytes(), &s).is_ok(),
        _ => false,
    }
}
fn tag(d: &Dev) -> String { format!("{}:{}", d.id, d.curve) }

/// People's identity keys and their properly signed devices (a device with a bad signature is left out).
pub async fn query(users: &[String]) -> Result<HashMap<String, UserKeys>, String> {
    let r: QueryOut = api::post("/api/e2ee/query", &json!({ "userIds": users })).await.map_err(err)?;
    Ok(r.users.into_iter().map(|(uid, u)| {
        let devices = match &u.identity {
            Some(idk) => u.devices.iter().filter(|d| verify(idk, &device_msg(&uid, &d.id, &d.curve25519, &d.ed25519), &d.signature))
                .map(|d| Dev { id: d.id.clone(), curve: d.curve25519.clone(), ed: d.ed25519.clone() }).collect(),
            None => vec![],
        };
        (uid, UserKeys { identity: u.identity, devices })
    }).collect())
}

// ───────────── Starting up, setting up, restoring ─────────────

/// Loads this browser's keys for the signed-in person (once per person per page load).
pub async fn boot(user: &str) -> Status {
    if BOOTED.with_borrow(|b| b.as_deref() == Some(user)) { return status(); }
    BOOTED.with_borrow_mut(|b| *b = Some(user.to_string()));
    set_status(Status::Loading);
    index_load(user).await;
    let _g = lock().await;
    let local = match load_local(user).await {
        Ok(l) => l,
        Err(e) => { set_status(Status::Unsupported(e)); return status(); }
    };
    let me: MeOut = match api::get("/api/e2ee/me").await {
        Ok(m) => m,
        // Offline: use what this browser has; the server checks again on the next call.
        Err(_) => { let s = if local.is_some() { Status::Ready } else { Status::NeedsRestore }; if let Some(l) = local { ENG.with_borrow_mut(|e| *e = Some(l)); } set_status(s); return status(); }
    };
    SERVER_BACKUP.set(me.backup.is_some());
    let same_identity = |l: &Eng| me.identity.as_deref() == Some(l.identity.ed25519_key().to_base64().as_str());
    match local {
        Some(l) if same_identity(&l) && me.devices.iter().any(|d| d.id == l.device_id) => {
            ENG.with_borrow_mut(|e| *e = Some(l));
            set_status(Status::Ready);
        }
        // The identity is still the person's, but this browser's device is gone (removed, or its registration never
        // finished): keep the identity and register a fresh device.
        Some(mut l) if same_identity(&l) => {
            l.device = Account::new();
            l.device_id = new_device_id();
            l.olm.clear();
            l.outbound.clear();
            ENG.with_borrow_mut(|e| *e = Some(l));
            match register_device().await {
                Ok(()) => set_status(Status::Ready),
                Err(e) => { ENG.with_borrow_mut(|x| *x = None); set_status(Status::Unsupported(e)); }
            }
        }
        other => {
            // This browser's keys were replaced elsewhere (or never existed here).
            if other.is_some() { forget_local(user).await; }
            if me.identity.is_some() {
                set_status(Status::NeedsRestore);
            } else {
                // First use anywhere: keys are made here at once (like Signal); a recovery passphrase is asked for
                // separately, to back them up.
                match auto_setup(user).await {
                    Ok(()) => set_status(Status::Ready),
                    Err(_) => {
                        // Another tab may have just set them up: its copy is in this browser's storage.
                        js::sleep(1500).await;
                        match load_local(user).await {
                            Ok(Some(l)) => { ENG.with_borrow_mut(|e| *e = Some(l)); set_status(Status::Ready); }
                            _ => set_status(Status::NeedsSetup),
                        }
                    }
                }
            }
        }
    }
    drop(_g);
    if ready() { let _ = sync().await; }
    status()
}

/// New keys for a person who has none yet, without a recovery passphrase (no backup until they set one).
async fn auto_setup(user: &str) -> Result<(), String> {
    let identity = Account::new();
    api::post::<Value, _>("/api/e2ee/identity", &json!({ "ed25519": identity.ed25519_key().to_base64(), "reset": false })).await.map_err(err)?;
    let eng = Eng {
        user: user.into(), device_id: new_device_id(), identity, device: Account::new(), backup_key: js::random(32), wrap: Value::Null,
        olm: HashMap::new(), inbound: HashMap::new(), outbound: HashMap::new(), verified: HashMap::new(),
    };
    ENG.with_borrow_mut(|e| *e = Some(eng));
    save().await?;
    register_device().await
}

fn new_device_id() -> String { js::random(10).iter().map(|b| (b'A' + b % 26) as char).collect() }

/// Registers this browser as a device (signed by the identity) and publishes its one-time and fallback keys.
async fn register_device() -> Result<(), String> {
    for _ in 0..3 {
        let body = ENG.with_borrow(|e| e.as_ref().map(|e| {
            let curve = e.device.curve25519_key().to_base64();
            let ed = e.device.ed25519_key().to_base64();
            let sig = e.identity.sign(device_msg(&e.user, &e.device_id, &curve, &ed).as_bytes()).to_base64();
            json!({ "id": e.device_id, "curve25519": curve, "ed25519": ed, "signature": sig, "name": browser_name() })
        })).ok_or("Not ready")?;
        match api::post::<Value, _>("/api/e2ee/devices", &body).await {
            Ok(_) => return publish_keys(0, true).await,
            Err(e) if e.status == 409 => ENG.with_borrow_mut(|x| if let Some(x) = x { x.device_id = new_device_id() }),
            Err(e) => return Err(err(e)),
        }
    }
    Err("Couldn't register this browser. Try again.".into())
}

fn browser_name() -> String {
    let ua = js::user_agent();
    let b = if ua.contains("Edg/") { "Edge" } else if ua.contains("Firefox/") { "Firefox" } else if ua.contains("Chrome/") { "Chrome" } else if ua.contains("Safari/") { "Safari" } else { "Browser" };
    let os = if ua.contains("iPhone") || ua.contains("iPad") { "iOS" } else if ua.contains("Android") { "Android" } else if ua.contains("Mac OS") { "macOS" } else if ua.contains("Windows") { "Windows" } else { "Linux" };
    format!("{b} on {os}")
}

/// Tops the server up to OTK_TARGET one-time keys (and a fallback key on first use). Keys are saved here before
/// they are published, so a key someone claims always has its private half in this browser.
async fn publish_keys(on_server: i64, fallback: bool) -> Result<(), String> {
    let (device, otks, fb) = ENG.with_borrow_mut(|e| {
        let e = e.as_mut()?;
        let want = OTK_TARGET.saturating_sub(on_server.max(0) as usize);
        if want > 0 { e.device.generate_one_time_keys(want); }
        if fallback { e.device.generate_fallback_key(); }
        let dev = e.device_id.clone();
        let sign = |e: &Eng, id: &str, k: &str| e.device.sign(otk_msg(&dev, id, k).as_bytes()).to_base64();
        let otks: Vec<Value> = e.device.one_time_keys().into_iter().map(|(id, k)| {
            let (id, k) = (id.to_base64(), k.to_base64());
            json!({ "keyId": id, "key": k, "signature": sign(e, &id, &k) })
        }).collect();
        let fb = if fallback { e.device.fallback_key().into_iter().next().map(|(id, k)| { let (id, k) = (id.to_base64(), k.to_base64()); json!({ "keyId": id, "key": k, "signature": sign(e, &id, &k) }) }) } else { None };
        Some((dev.clone(), otks, fb))
    }).ok_or("Not ready")?;
    if otks.is_empty() && fb.is_none() { return Ok(()); }
    save().await?;
    api::post::<Value, _>(&format!("/api/e2ee/devices/{device}/keys"), &json!({ "oneTimeKeys": otks, "fallback": fb })).await.map_err(err)?;
    ENG.with_borrow_mut(|e| if let Some(e) = e { e.device.mark_keys_as_published() });
    save().await
}

#[derive(Serialize, Deserialize)]
struct Backup { v: u32, kdf: String, iter: u32, salt: String, wkey: String, ct: String }
#[derive(Serialize, Deserialize)]
struct BackupPayload { v: u32, user: String, identity: Value, inbound: Vec<InSaved> }

/// Wraps the backup key with a key derived from the passphrase (new salt each time).
async fn wrap_with(pass: &str, backup_key: &[u8]) -> Result<Value, String> {
    let salt = js::random(16);
    let pk = js::pbkdf2(pass, &salt, PBKDF2_ITERATIONS).await.map_err(jerr)?;
    let wkey = js::aes_seal(&pk, backup_key).await.map_err(jerr)?;
    Ok(json!({ "iter": PBKDF2_ITERATIONS, "salt": base64_encode(&salt), "wkey": base64_encode(&wkey) }))
}

/// Uploads {identity, inbound sessions} encrypted with the backup key. Needs no passphrase (the wrapped key is reused).
pub async fn upload_backup() -> Result<(), String> {
    let Some((payload, key, wrap)) = ENG.with_borrow(|e| e.as_ref().map(|e| {
        let p = BackupPayload { v: 1, user: e.user.clone(), identity: serde_json::to_value(e.identity.pickle()).unwrap_or(Value::Null), inbound: e.inbound.values().map(pickle_in).collect() };
        (serde_json::to_vec(&p).unwrap_or_default(), e.backup_key.clone(), e.wrap.clone())
    })) else { return Ok(()) };
    // No recovery passphrase yet: nothing to back up with.
    if wrap.is_null() { return Ok(()); }
    let k = js::aes_import(&key).await.map_err(jerr)?;
    let ct = js::aes_seal(&k, &payload).await.map_err(jerr)?;
    let blob = Backup {
        v: 1, kdf: "PBKDF2-SHA256".into(), iter: wrap["iter"].as_u64().unwrap_or(PBKDF2_ITERATIONS as u64) as u32,
        salt: wrap["salt"].as_str().unwrap_or_default().into(), wkey: wrap["wkey"].as_str().unwrap_or_default().into(), ct: base64_encode(&ct),
    };
    let data = serde_json::to_string(&blob).unwrap_or_default();
    api::post::<Value, _>("/api/e2ee/backup", &json!({ "data": data })).await.map_err(err)?;
    SERVER_BACKUP.set(true);
    Ok(())
}

/// A new recovery key: 24 characters from a 32-letter alphabet (120 bits), in groups of four. It takes the place of
/// a passphrase: the key backup is wrapped with it the same way.
pub fn new_recovery_key() -> String {
    const ABC: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let raw: Vec<char> = js::random(24).iter().map(|b| ABC[(*b as usize) % 32] as char).collect();
    raw.chunks(4).map(|c| c.iter().collect::<String>()).collect::<Vec<_>>().join("-")
}

/// What someone typed, as a recovery key (any case, spaces or dashes), when it has a key's shape.
pub fn normalize_key(typed: &str) -> Option<String> {
    let raw: Vec<char> = typed.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_uppercase()).collect();
    (raw.len() == 24).then(|| raw.chunks(4).map(|c| c.iter().collect::<String>()).collect::<Vec<_>>().join("-"))
}

pub fn passphrase_problem(p: &str) -> Option<String> {
    if p.chars().count() < MIN_PASSPHRASE { return Some(format!("Use at least {MIN_PASSPHRASE} characters.")); }
    None
}

/// First use: a new identity and device, and the first backup, protected by `pass`.
/// `reset`: the person lost their passphrase and starts over (old encrypted messages can't be read any more).
pub async fn setup(user: &str, pass: &str, reset: bool) -> Result<(), String> {
    if let Some(p) = passphrase_problem(pass) { return Err(p); }
    let _g = lock().await;
    let identity = Account::new();
    let backup_key = js::random(32);
    let wrap = wrap_with(pass, &backup_key).await?;
    api::post::<Value, _>("/api/e2ee/identity", &json!({ "ed25519": identity.ed25519_key().to_base64(), "reset": reset })).await.map_err(err)?;
    let eng = Eng {
        user: user.into(), device_id: new_device_id(), identity, device: Account::new(), backup_key, wrap,
        olm: HashMap::new(), inbound: HashMap::new(), outbound: HashMap::new(), verified: HashMap::new(),
    };
    ENG.with_borrow_mut(|e| *e = Some(eng));
    BOOTED.with_borrow_mut(|b| *b = Some(user.to_string()));
    save().await?;
    register_device().await?;
    upload_backup().await?;
    set_status(Status::Ready);
    drop(_g);
    changed();
    Ok(())
}

/// A new browser (or a cleared one): opens the backup with the passphrase, keeps the identity, adds this device.
pub async fn restore(user: &str, pass: &str) -> Result<(), String> {
    let _g = lock().await;
    let r: Value = api::get("/api/e2ee/backup").await.map_err(err)?;
    let blob: Backup = serde_json::from_str(r["data"].as_str().unwrap_or_default()).map_err(|_| "The key backup is damaged.".to_string())?;
    let salt = base64_decode(&blob.salt).map_err(|_| "The key backup is damaged.".to_string())?;
    let wrong = || "That recovery key didn't work. Check it and try again.".to_string();
    let wkey = base64_decode(&blob.wkey).map_err(|_| wrong())?;
    // A recovery key typed in any case or spacing, or a passphrase set before recovery keys, exactly as typed.
    let mut tries = vec![pass.to_string()];
    if let Some(k) = normalize_key(pass).filter(|k| k != pass) { tries.insert(0, k); }
    let mut backup_key = None;
    for t in tries {
        let pk = js::pbkdf2(&t, &salt, blob.iter).await.map_err(jerr)?;
        if let Ok(k) = js::aes_open(&pk, &wkey).await { backup_key = Some(k); break; }
    }
    let backup_key = backup_key.ok_or_else(wrong)?;
    let k = js::aes_import(&backup_key).await.map_err(jerr)?;
    let plain = js::aes_open(&k, &base64_decode(&blob.ct).map_err(|_| wrong())?).await.map_err(|_| wrong())?;
    let p: BackupPayload = serde_json::from_slice(&plain).map_err(|_| "The key backup is damaged.".to_string())?;
    if p.user != user { return Err("This key backup belongs to someone else.".into()); }
    let identity = Account::from_pickle(serde_json::from_value(p.identity).map_err(|_| "The key backup is damaged.".to_string())?);
    let me: MeOut = api::get("/api/e2ee/me").await.map_err(err)?;
    if me.identity.as_deref() != Some(identity.ed25519_key().to_base64().as_str()) { return Err("This key backup is out of date. Use “Start over” to set up new keys.".into()); }
    let wrap = json!({ "iter": blob.iter, "salt": blob.salt, "wkey": blob.wkey });
    let mut eng = Eng {
        user: user.into(), device_id: new_device_id(), identity, device: Account::new(), backup_key, wrap,
        olm: HashMap::new(), inbound: HashMap::new(), outbound: HashMap::new(), verified: HashMap::new(),
    };
    for x in p.inbound { if let Some((id, n)) = unpickle_in(x) { eng.add_inbound(id, n); } }
    ENG.with_borrow_mut(|e| *e = Some(eng));
    BOOTED.with_borrow_mut(|b| *b = Some(user.to_string()));
    save().await?;
    register_device().await?;
    set_status(Status::Ready);
    drop(_g);
    let _ = sync().await;
    Ok(())
}

/// A new recovery passphrase (this browser holds the backup key, so the old passphrase isn't needed).
pub async fn change_passphrase(pass: &str) -> Result<(), String> {
    if let Some(p) = passphrase_problem(pass) { return Err(p); }
    let _g = lock().await;
    let key = ENG.with_borrow(|e| e.as_ref().map(|e| e.backup_key.clone())).ok_or("Set up encryption first.")?;
    let wrap = wrap_with(pass, &key).await?;
    ENG.with_borrow_mut(|e| if let Some(e) = e { e.wrap = wrap });
    save().await?;
    upload_backup().await?;
    drop(_g);
    changed();
    Ok(())
}

// ───────────── Receiving room keys (to-device) ─────────────

#[derive(Deserialize)]
struct InboxMsg { id: i64, sender: String, #[serde(rename = "senderDevice")] sender_device: String, content: String }
#[derive(Deserialize)]
struct Inbox { messages: Vec<InboxMsg>, #[serde(rename = "otkCount")] otk_count: i64 }

/// Fetches and opens this device's to-device messages (room keys). Returns whether new keys arrived.
pub async fn sync() -> Result<bool, String> {
    if !ready() { return Ok(false); }
    let _g = lock().await;
    sync_inner().await
}

async fn sync_inner() -> Result<bool, String> {
    let dev = my_device().ok_or("Not ready")?;
    let mut got = false;
    for _ in 0..20 {
        let r: Inbox = match api::get(&format!("/api/e2ee/to-device?device={dev}")).await {
            Ok(r) => r,
            Err(e) if e.status == 410 => { lost_device().await; return Ok(false); }
            Err(e) => return Err(err(e)),
        };
        if r.otk_count < OTK_LOW { let _ = publish_keys(r.otk_count, false).await; }
        if r.messages.is_empty() { break; }
        let max_id = r.messages.iter().map(|m| m.id).max().unwrap_or(0);
        // 1. Olm-decrypt (this also creates sessions from pre-key messages).
        let mut opened: Vec<(InboxMsg, String, Value)> = vec![];
        for m in r.messages {
            let Ok(c) = serde_json::from_str::<Value>(&m.content) else { continue };
            let (k, t, b) = (c["k"].as_str().unwrap_or_default().to_string(), c["t"].as_u64().unwrap_or(9) as usize, c["b"].as_str().unwrap_or_default());
            let Ok(bytes) = base64_decode(b) else { continue };
            let Ok(msg) = OlmMessage::from_parts(t, &bytes) else { continue };
            let Ok(curve) = Curve25519PublicKey::from_base64(&k) else { continue };
            let plain = ENG.with_borrow_mut(|e| {
                let e = e.as_mut()?;
                let list = e.olm.entry(k.clone()).or_default();
                for s in list.iter_mut() { if let Ok(p) = s.decrypt(&msg) { return Some(p); } }
                if let OlmMessage::PreKey(pk) = &msg {
                    if let Ok(r) = e.device.create_inbound_session(OlmConfig::version_1(), curve, pk) {
                        e.olm.entry(k.clone()).or_default().insert(0, r.session);
                        return Some(r.plaintext);
                    }
                }
                None
            });
            if let Some(p) = plain.and_then(|p| serde_json::from_slice::<Value>(&p).ok()) { opened.push((m, k, p)); }
        }
        save().await?;
        // 2. Check who sent each key (signed device of that person) and that it was meant for this device.
        let mut senders: Vec<String> = opened.iter().map(|o| o.0.sender.clone()).collect();
        senders.sort();
        senders.dedup();
        let keys = if senders.is_empty() { HashMap::new() } else { query(&senders).await? };
        let me = my_user().unwrap_or_default();
        for (m, k, p) in opened {
            let signed = keys.get(&m.sender).is_some_and(|u| u.devices.iter().any(|d| d.id == m.sender_device && d.curve == k));
            let for_me = p["to"]["u"] == json!(me) && p["to"]["d"] == json!(dev) && p["from"]["u"] == json!(m.sender) && p["from"]["d"] == json!(m.sender_device);
            if !signed || !for_me || p["type"] != "room_key" { continue; }
            let (channel, sid, key) = (p["c"].as_str().unwrap_or_default(), p["sid"].as_str().unwrap_or_default(), p["key"].as_str().unwrap_or_default());
            let Ok(sk) = SessionKey::from_base64(key) else { continue };
            let s = InboundGroupSession::new(&sk, MegolmConfig::version_1());
            if s.session_id() != sid || channel.is_empty() { continue; }
            got |= ENG.with_borrow_mut(|e| e.as_mut().map(|e| e.add_inbound(sid.to_string(), In { s, sender_key: k.clone(), user: m.sender.clone(), channel: channel.to_string() })).unwrap_or(false));
        }
        save().await?;
        api::post::<Value, _>("/api/e2ee/to-device/ack", &json!({ "device": dev, "upTo": max_id })).await.map_err(err)?;
    }
    if got { let _ = upload_backup().await; changed(); }
    Ok(got)
}

/// The server no longer knows this device (keys were reset from another browser): ask to restore.
async fn lost_device() {
    if let Some(u) = my_user() { forget_local(&u).await; }
    ENG.with_borrow_mut(|e| *e = None);
    set_status(Status::NeedsRestore);
}

// ───────────── Sending ─────────────

#[derive(Deserialize)]
struct ChannelInfo { members: Vec<String> }

/// Encrypts a message for a chat: shares this sender's Megolm session with every member device that doesn't have
/// it yet (rotating it first when needed), then encrypts. The caller posts the result.
pub async fn encrypt(channel: &str, plain: &Plain) -> Result<Cipher, String> {
    if !ready() { return Err("Set up end-to-end encryption first.".into()); }
    let _g = lock().await;
    let info: ChannelInfo = api::get(&format!("/api/e2ee/channels/{channel}")).await.map_err(err)?;
    let mut members = info.members.clone();
    members.sort();
    let keys = query(&members).await?;
    let (me, my_dev, my_curve) = ENG.with_borrow(|e| e.as_ref().map(|e| (e.user.clone(), e.device_id.clone(), e.curve()))).ok_or("Not ready")?;
    let targets: Vec<(String, Dev)> = members.iter().flat_map(|u| keys.get(u).map(|k| k.devices.iter().filter(|d| d.id != my_dev).map(|d| (u.clone(), d.clone())).collect::<Vec<_>>()).unwrap_or_default()).collect();
    let now = js_sys::Date::now();
    let rotated = ENG.with_borrow_mut(|e| {
        let e = e.as_mut()?;
        let need = match e.outbound.get(channel) {
            None => true,
            Some(o) => o.users != members || o.count >= ROTATE_MESSAGES || now - o.created > ROTATE_MS
                || o.shared.iter().any(|s| !targets.iter().any(|(_, d)| &tag(d) == s)),
        };
        if need {
            let gs = GroupSession::new(MegolmConfig::version_1());
            let own = InboundGroupSession::new(&gs.session_key(), MegolmConfig::version_1());
            e.inbound.insert(gs.session_id(), In { s: own, sender_key: my_curve.clone(), user: me.clone(), channel: channel.to_string() });
            e.outbound.insert(channel.to_string(), Out { s: gs, created: now, count: 0, users: members.clone(), shared: vec![] });
        }
        Some(need)
    }).unwrap_or(false);
    let shared: Vec<String> = ENG.with_borrow(|e| e.as_ref().and_then(|e| e.outbound.get(channel)).map(|o| o.shared.clone())).unwrap_or_default();
    let need: Vec<(String, Dev)> = targets.into_iter().filter(|(_, d)| !shared.contains(&tag(d))).collect();
    // Olm sessions for devices this browser hasn't talked to yet: claim a one-time key each.
    let missing: Vec<&Dev> = need.iter().map(|(_, d)| d).filter(|d| ENG.with_borrow(|e| e.as_ref().is_some_and(|e| e.olm.get(&d.curve).is_none_or(|l| l.is_empty())))).collect();
    if !missing.is_empty() {
        let ids: Vec<&str> = missing.iter().map(|d| d.id.as_str()).collect();
        let claimed: HashMap<String, Value> = api::post("/api/e2ee/claim", &json!({ "deviceIds": ids })).await.map_err(err)?;
        ENG.with_borrow_mut(|e| if let Some(e) = e.as_mut() {
            for d in &missing {
                let Some(k) = claimed.get(&d.id) else { continue };
                let (kid, key, sig) = (k["keyId"].as_str().unwrap_or_default(), k["key"].as_str().unwrap_or_default(), k["signature"].as_str().unwrap_or_default());
                if !verify(&d.ed, &otk_msg(&d.id, kid, key), sig) { continue; }
                let (Ok(curve), Ok(otk)) = (Curve25519PublicKey::from_base64(&d.curve), Curve25519PublicKey::from_base64(key)) else { continue };
                if let Ok(s) = e.device.create_outbound_session(OlmConfig::version_1(), curve, otk) { e.olm.entry(d.curve.clone()).or_default().insert(0, s); }
            }
        });
    }
    // The room key, Olm-encrypted for each device.
    let (msgs, tags) = ENG.with_borrow_mut(|e| {
        let mut msgs: Vec<Value> = vec![];
        let mut tags: Vec<String> = vec![];
        let Some(e) = e.as_mut() else { return (msgs, tags) };
        let Eng { outbound, olm, .. } = e;
        let Some(out) = outbound.get(channel) else { return (msgs, tags) };
        let (sid, key) = (out.s.session_id(), out.s.session_key().to_base64());
        for (u, d) in &need {
            let Some(s) = olm.get_mut(&d.curve).and_then(|l| l.first_mut()) else { continue };
            let payload = json!({ "type": "room_key", "c": channel, "sid": sid, "key": key, "from": { "u": me, "d": my_dev }, "to": { "u": u, "d": d.id } });
            let Ok(m) = s.encrypt(payload.to_string()) else { continue };
            let (t, b) = m.to_parts();
            msgs.push(json!({ "device": d.id, "content": json!({ "k": my_curve, "t": t, "b": base64_encode(&b) }).to_string() }));
            tags.push(tag(d));
        }
        (msgs, tags)
    });
    save().await?;
    if !msgs.is_empty() {
        api::post::<Value, _>("/api/e2ee/to-device", &json!({ "fromDevice": my_dev, "messages": msgs })).await.map_err(err)?;
        ENG.with_borrow_mut(|e| if let Some(o) = e.as_mut().and_then(|e| e.outbound.get_mut(channel)) { o.shared.extend(tags) });
    }
    let text = serde_json::to_string(plain).unwrap_or_default();
    let cipher = ENG.with_borrow_mut(|e| {
        let o = e.as_mut()?.outbound.get_mut(channel)?;
        let m = o.s.encrypt(text.as_bytes());
        o.count += 1;
        Some(Cipher { ciphertext: m.to_base64(), sender_key: my_curve.clone(), device_id: my_dev.clone(), session_id: o.s.session_id() })
    }).ok_or("Couldn't encrypt the message.")?;
    save().await?;
    if rotated { let _ = upload_backup().await; }
    Ok(cipher)
}

// ───────────── Reading ─────────────

/// Opens a message with the keys this browser has now (no network).
pub fn open_now(msg_id: &str, channel: &str, author: &str, c: &Cipher) -> Dec {
    if let Some(p) = PLAIN.with_borrow(|m| m.get(msg_id).filter(|x| x.0 == c.ciphertext).map(|x| x.1.clone())) { return Dec::Ok(p); }
    let r = ENG.with_borrow_mut(|e| {
        let Some(e) = e.as_mut() else { return Dec::Missing };
        let Some(i) = e.inbound.get_mut(&c.session_id) else { return Dec::Missing };
        // The key must have come from the author's device, for this chat.
        if i.sender_key != c.sender_key || i.user != author || i.channel != channel { return Dec::Unreadable; }
        let Ok(m) = MegolmMessage::from_base64(&c.ciphertext) else { return Dec::Unreadable };
        match i.s.decrypt(&m) {
            Ok(d) => match serde_json::from_slice::<Plain>(&d.plaintext) {
                Ok(p) if p.c == channel => Dec::Ok(p),
                _ => Dec::Unreadable,
            },
            Err(_) => Dec::Unreadable,
        }
    });
    if let Dec::Ok(p) = &r { PLAIN.with_borrow_mut(|m| { m.insert(msg_id.to_string(), (c.ciphertext.clone(), p.clone())); }); }
    r
}

// ───────────── On-device search index ─────────────
//
// The server can't search encrypted messages, so this browser keeps its own index of the text it has opened:
// one IndexedDB record per person, AES-GCM encrypted with the same non-extractable local key as the key store.
// Deleted messages are dropped when the chat shows them as deleted; disappearing ones by their expiry time, and
// messages the server no longer has when the chat is loaded without them.

/// One opened message in the search index.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Indexed {
    /// Chat id.
    pub c: String,
    pub id: String,
    /// Author's name.
    pub a: String,
    /// Sent at (ISO time).
    pub at: String,
    /// Disappears at (ISO time).
    #[serde(default)]
    pub exp: Option<String>,
    /// A thread reply (not in the chat's main list).
    #[serde(default)]
    pub r: bool,
    /// The text.
    pub t: String,
}

/// Most messages kept (the oldest go first).
const INDEX_MAX: usize = 20_000;

#[derive(Default)]
struct Idx {
    user: String,
    loaded: bool,
    map: HashMap<String, Indexed>,
    /// Removed before the saved copy was loaded (so loading doesn't bring them back).
    gone: std::collections::HashSet<String>,
    dirty: bool,
    saving: bool,
}

thread_local! { static IDX: RefCell<Idx> = RefCell::new(Idx::default()); }

fn iso_ms(iso: &str) -> f64 { js_sys::Date::parse(iso) }
fn expired(e: &Indexed, now: f64) -> bool { e.exp.as_deref().is_some_and(|x| { let t = iso_ms(x); !t.is_nan() && t <= now }) }

async fn index_load(user: &str) {
    IDX.with_borrow_mut(|i| if i.user != user { *i = Idx { user: user.to_string(), ..Idx::default() } });
    if IDX.with_borrow(|i| i.loaded) { return; }
    let saved: Vec<Indexed> = async {
        let v = js::idb_get(&format!("search:{user}")).await.ok()?;
        if v.is_undefined() || v.is_null() { return None; }
        let key = wrap_key().await.ok()?;
        let plain = js::aes_open(&key, &js::to_vec(&v)).await.ok()?;
        serde_json::from_slice(&plain).ok()
    }.await.unwrap_or_default();
    let now = js_sys::Date::now();
    let changed = IDX.with_borrow_mut(|i| {
        if i.user != user || i.loaded { return false; }
        let mut changed = !i.gone.is_empty() || i.dirty;
        for e in saved {
            if i.gone.contains(&e.id) || expired(&e, now) { changed = true; continue; }
            i.map.entry(e.id.clone()).or_insert(e);
        }
        i.gone.clear();
        i.loaded = true;
        changed
    });
    if changed { index_save_soon(); }
}

/// Writes the index (once at a time, shortly after the last change).
fn index_save_soon() {
    let start = IDX.with_borrow_mut(|i| { i.dirty = true; if i.saving || !i.loaded { false } else { i.saving = true; true } });
    if !start { return; }
    leptos::task::spawn_local(async move {
        loop {
            js::sleep(400).await;
            let Some((user, text)) = IDX.with_borrow_mut(|i| {
                i.dirty = false;
                let mut list: Vec<&Indexed> = i.map.values().collect();
                list.sort_by(|a, b| b.at.cmp(&a.at));
                list.truncate(INDEX_MAX);
                (!i.user.is_empty()).then(|| (i.user.clone(), serde_json::to_vec(&list).unwrap_or_default()))
            }) else { break };
            if let Ok(key) = wrap_key().await {
                if let Ok(sealed) = js::aes_seal(&key, &text).await { let _ = js::idb_put(&format!("search:{user}"), &js::bytes(&sealed)).await; }
            }
            if !IDX.with_borrow(|i| i.dirty) { break; }
        }
        IDX.with_borrow_mut(|i| i.saving = false);
    });
}

/// Adds (or updates) an opened message. Empty text and expired messages are removed instead.
pub fn index_put(e: Indexed) {
    if e.t.trim().is_empty() || expired(&e, js_sys::Date::now()) { index_drop(&e.id); return; }
    let Some(me) = my_user() else { return };
    let changed = IDX.with_borrow_mut(|i| {
        if i.user != me { return false; }
        if i.map.get(&e.id) == Some(&e) { return false; }
        i.gone.remove(&e.id);
        i.map.insert(e.id.clone(), e);
        true
    });
    if changed { index_save_soon(); }
}

/// Removes a message (deleted or gone).
pub fn index_drop(id: &str) {
    let changed = IDX.with_borrow_mut(|i| {
        let had = i.map.remove(id).is_some();
        if !i.loaded { i.gone.insert(id.to_string()); }
        had
    });
    if changed { index_save_soon(); }
}

/// A chat's main list was loaded from `oldest` on: indexed messages in that window that it doesn't have are gone.
pub fn index_window(channel: &str, oldest: &str, present: &[&str]) {
    let gone: Vec<String> = IDX.with_borrow(|i| i.map.values()
        .filter(|e| e.c == channel && !e.r && e.at.as_str() >= oldest && !present.contains(&e.id.as_str()))
        .map(|e| e.id.clone()).collect());
    for id in gone { index_drop(&id); }
}

/// Opened messages whose text contains `term` (any case), newest first; only in `channel` when given.
pub fn index_search(term: &str, channel: Option<&str>, limit: usize) -> Vec<Indexed> {
    let term = term.trim().to_lowercase();
    if term.chars().count() < 2 { return vec![]; }
    let now = js_sys::Date::now();
    let (mut hits, old): (Vec<Indexed>, Vec<String>) = IDX.with_borrow(|i| {
        let mine = my_user().is_some_and(|u| u == i.user);
        let mut hits = vec![];
        let mut old = vec![];
        if !mine { return (hits, old); }
        for e in i.map.values() {
            if channel.is_some_and(|c| c != e.c) { continue; }
            if expired(e, now) { old.push(e.id.clone()); continue; }
            if e.t.to_lowercase().contains(&term) { hits.push(e.clone()); }
        }
        (hits, old)
    });
    for id in old { index_drop(&id); }
    hits.sort_by(|a, b| b.at.cmp(&a.at));
    hits.truncate(limit);
    hits
}

// ───────────── Files ─────────────

/// Encrypts file bytes with a fresh AES-256-GCM key: (ciphertext, key, nonce) in base64 for the message.
pub async fn seal_file(data: &[u8]) -> Result<(Vec<u8>, String, String), String> {
    let (raw, iv) = (js::random(32), js::random(12));
    let k = js::aes_import(&raw).await.map_err(jerr)?;
    let ct = js::aes_encrypt_iv(&k, &iv, data).await.map_err(jerr)?;
    Ok((ct, base64_encode(&raw), base64_encode(&iv)))
}
pub async fn open_file(data: &[u8], key: &str, iv: &str) -> Result<Vec<u8>, String> {
    let (raw, iv) = (base64_decode(key).map_err(|_| "Bad key")?, base64_decode(iv).map_err(|_| "Bad nonce")?);
    let k = js::aes_import(&raw).await.map_err(jerr)?;
    js::aes_decrypt_iv(&k, &iv, data).await.map_err(|_| "This file couldn't be decrypted.".to_string())
}

// ───────────── Safety numbers and verification ─────────────

/// Signal-style: 5 200 rounds of SHA-512 over (version, key, person) → 30 digits per person; the two halves in a
/// fixed order, so both people see the same 60 digits.
pub async fn safety_number(a_user: &str, a_key: &str, b_user: &str, b_key: &str) -> Result<String, String> {
    let (a, b) = (fingerprint(a_user, a_key).await?, fingerprint(b_user, b_key).await?);
    Ok(if a <= b { format!("{a}{b}") } else { format!("{b}{a}") })
}

async fn fingerprint(user: &str, key: &str) -> Result<String, String> {
    let k = base64_decode(key).map_err(|_| "Bad key".to_string())?;
    let mut buf = vec![0u8, 0u8];
    buf.extend(&k);
    buf.extend(user.as_bytes());
    let mut h = js::sha512(&buf).await.map_err(jerr)?;
    for _ in 1..5200 {
        let mut x = h.clone();
        x.extend(&k);
        h = js::sha512(&x).await.map_err(jerr)?;
    }
    Ok(digits(&h))
}

pub fn digits(h: &[u8]) -> String {
    (0..6).map(|i| {
        let n = h[i * 5..i * 5 + 5].iter().fold(0u64, |a, b| (a << 8) | *b as u64);
        format!("{:05}", n % 100_000)
    }).collect()
}

/// 60 digits as 12 groups of 5.
pub fn groups(n: &str) -> Vec<String> { n.as_bytes().chunks(5).map(|c| String::from_utf8_lossy(c).into_owned()).collect() }

pub fn is_verified(user: &str, keys: &UserKeys) -> bool {
    ENG.with_borrow(|e| e.as_ref().and_then(|e| e.verified.get(user)).is_some_and(|f| *f == keys.fingerprint()))
}
/// "Mark as verified" (stored on this device only) or clear it.
pub async fn set_verified(user: &str, keys: Option<&UserKeys>) -> Result<(), String> {
    ENG.with_borrow_mut(|e| if let Some(e) = e.as_mut() {
        match keys { Some(k) => { e.verified.insert(user.to_string(), k.fingerprint()); } None => { e.verified.remove(user); } }
    });
    let _g = lock().await;
    save().await?;
    changed();
    Ok(())
}
pub fn was_verified(user: &str) -> bool { ENG.with_borrow(|e| e.as_ref().is_some_and(|e| e.verified.contains_key(user))) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safety_digits() {
        let h: Vec<u8> = (0..64).collect();
        let d = digits(&h);
        assert_eq!(d.len(), 30);
        assert!(d.chars().all(|c| c.is_ascii_digit()));
        assert_eq!(groups(&format!("{d}{d}")).len(), 12);
    }

    #[test]
    fn megolm_round_trip_and_late_joiner() {
        let mut out = GroupSession::new(MegolmConfig::version_1());
        let mut early = InboundGroupSession::new(&out.session_key(), MegolmConfig::version_1());
        let first = out.encrypt(b"before");
        let mut late = InboundGroupSession::new(&out.session_key(), MegolmConfig::version_1());
        let second = out.encrypt(b"after");
        assert_eq!(early.decrypt(&first).unwrap().plaintext, b"before");
        assert!(late.decrypt(&first).is_err(), "someone who got the key later can't read earlier messages");
        assert_eq!(late.decrypt(&second).unwrap().plaintext, b"after");
    }

    #[test]
    fn olm_room_key_and_signatures() {
        let identity = Account::new();
        let mut bob = Account::new();
        let alice = Account::new();
        let curve = bob.curve25519_key().to_base64();
        let ed = bob.ed25519_key().to_base64();
        let sig = identity.sign(device_msg("bob", "BOBDEVICE1", &curve, &ed).as_bytes()).to_base64();
        assert!(verify(&identity.ed25519_key().to_base64(), &device_msg("bob", "BOBDEVICE1", &curve, &ed), &sig));
        assert!(!verify(&identity.ed25519_key().to_base64(), &device_msg("eve", "BOBDEVICE1", &curve, &ed), &sig));
        bob.generate_one_time_keys(1);
        let (_, otk) = bob.one_time_keys().into_iter().next().unwrap();
        bob.mark_keys_as_published();
        let mut s = alice.create_outbound_session(OlmConfig::version_1(), bob.curve25519_key(), otk).unwrap();
        let m = s.encrypt("room key").unwrap();
        let (t, b) = m.to_parts();
        let m2 = OlmMessage::from_parts(t, &b).unwrap();
        let OlmMessage::PreKey(pk) = &m2 else { panic!("first message is a pre-key message") };
        let r = bob.create_inbound_session(OlmConfig::version_1(), alice.curve25519_key(), pk).unwrap();
        assert_eq!(r.plaintext, b"room key");
    }

    #[test]
    fn pickles_survive_json() {
        let a = Account::new();
        let v = serde_json::to_value(a.pickle()).unwrap();
        let b = Account::from_pickle(serde_json::from_value(v).unwrap());
        assert_eq!(a.ed25519_key(), b.ed25519_key());
        let g = GroupSession::new(MegolmConfig::version_1());
        let i = InboundGroupSession::new(&g.session_key(), MegolmConfig::version_1());
        let saved = pickle_in(&In { s: i, sender_key: "k".into(), user: "u".into(), channel: "c".into() });
        let (id, back) = unpickle_in(saved).unwrap();
        assert_eq!(id, g.session_id());
        assert_eq!(back.channel, "c");
    }
}
