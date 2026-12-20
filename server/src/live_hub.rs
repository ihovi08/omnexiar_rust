//! Live updates: the Rust stand-in for the Socket.IO server in server.ts and src/lib/realtime.ts (emitTo).
//! Events go into one in-process buffer with a running sequence number; each browser tab long-polls
//! GET /api/live (live_api.rs) with the last number it saw and gets every event since then that is meant for it:
//! its own user ("user:<id>" rooms in Next), the chats and boards it has open (rooms it joined), or all staff
//! ("presence"). A poll with nothing to deliver waits up to 25 seconds, so an event reaches open tabs at once.
//! The buffer holds the last few thousand events; a tab that fell further behind (or a restarted server) gets
//! `reset`, and refetches what it shows, as Next pages do on a socket reconnect.
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, OnceLock};
use tokio::sync::watch;

/// Who an event is for.
#[derive(Clone, Debug)]
pub enum To {
    /// One person, in every tab they have open (the "user:<id>" room).
    User(String),
    /// Everyone who has this room open and passed its access check ("channel:<id>", "board:<id>").
    Room(String),
    /// Every signed-in staff tab (presence is internal: clients never get it).
    Staff,
}

#[derive(Clone, Debug)]
pub struct Ev {
    pub seq: u64,
    pub to: To,
    /// Socket.IO's socket.to(room) leaves out the sender; this leaves out the sending person.
    pub skip: Option<String>,
    pub name: String,
    pub data: Value,
}

const KEEP: usize = 4096;

struct Hub {
    buf: VecDeque<Ev>,
    last: u64,
    /// person → (polls waiting now, when the last one ended in ms): "online" while a tab is connected.
    conns: HashMap<String, (u32, i64)>,
}

fn now_ms() -> i64 { chrono::Utc::now().timestamp_millis() }

/// Sequence numbers start at the boot time, so a restarted server never repeats a number a tab already holds.
fn base() -> u64 {
    static B: OnceLock<u64> = OnceLock::new();
    *B.get_or_init(|| now_ms() as u64 * 1000)
}

fn hub() -> &'static Mutex<Hub> {
    static H: OnceLock<Mutex<Hub>> = OnceLock::new();
    H.get_or_init(|| Mutex::new(Hub { buf: VecDeque::new(), last: base(), conns: HashMap::new() }))
}

fn bell() -> &'static watch::Sender<u64> {
    static T: OnceLock<watch::Sender<u64>> = OnceLock::new();
    T.get_or_init(|| watch::channel(base()).0)
}

/// emitTo(room, event, payload).
pub fn emit(to: To, name: &str, data: Value, skip: Option<&str>) {
    let seq = {
        let mut h = hub().lock().unwrap_or_else(|e| e.into_inner());
        h.last += 1;
        let seq = h.last;
        h.buf.push_back(Ev { seq, to, skip: skip.map(String::from), name: name.into(), data });
        while h.buf.len() > KEEP { h.buf.pop_front(); }
        seq
    };
    bell().send_replace(seq);
}

pub fn to_user(uid: &str, name: &str, data: Value) { emit(To::User(uid.into()), name, data, None) }
pub fn to_room(room: &str, name: &str, data: Value, skip: Option<&str>) { emit(To::Room(room.into()), name, data, skip) }

/// A new waiter on the bell (subscribe before reading the buffer, so nothing slips between the two).
pub fn subscribe() -> watch::Receiver<u64> {
    let mut rx = bell().subscribe();
    rx.borrow_and_update();
    rx
}

/// What happened after `cursor`: Err(latest) when the tab must start over (unknown cursor or fallen behind).
pub fn since(cursor: u64) -> Result<(u64, Vec<Ev>), u64> {
    let h = hub().lock().unwrap_or_else(|e| e.into_inner());
    let oldest_known = h.buf.front().map(|e| e.seq - 1).unwrap_or(h.last);
    if cursor < oldest_known || cursor > h.last || cursor < base() {
        return Err(h.last);
    }
    Ok((h.last, h.buf.iter().filter(|e| e.seq > cursor).cloned().collect()))
}

// ───────────── Presence (who has Omnexiar open) ─────────────

/// While a poll waits the person counts as online; dropping the guard (answered or the tab went away) ends it.
pub struct Online { uid: String }
impl Online {
    pub fn start(uid: &str, staff: bool) -> Option<Self> {
        if !staff { return None; }
        let fresh = {
            let mut h = hub().lock().unwrap_or_else(|e| e.into_inner());
            let t = now_ms();
            let e = h.conns.entry(uid.to_string()).or_insert((0, 0));
            let fresh = e.0 == 0 && t - e.1 > 40_000;
            e.0 += 1;
            fresh
        };
        // Someone came online: tell the other staff tabs (Socket.IO "presence").
        if fresh { emit(To::Staff, "presence", json!(online_ids()), None); }
        Some(Self { uid: uid.to_string() })
    }
}
impl Drop for Online {
    fn drop(&mut self) {
        let mut h = hub().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(e) = h.conns.get_mut(&self.uid) {
            e.0 = e.0.saturating_sub(1);
            e.1 = now_ms();
        }
    }
}

/// Staff with Omnexiar open: a poll waiting now, or one answered in the last 40 seconds (the next is on its way).
pub fn online_ids() -> Vec<String> {
    let mut h = hub().lock().unwrap_or_else(|e| e.into_inner());
    let t = now_ms();
    if h.conns.len() > 5000 { h.conns.retain(|_, (n, at)| *n > 0 || t - *at < 40_000); }
    h.conns.iter().filter(|(_, (n, at))| *n > 0 || t - *at < 40_000).map(|(k, _)| k.clone()).collect()
}

// ───────────── Live notifications (the emit in src/lib/notify.ts) ─────────────

/// Company quiet hours (notify-prefs.ts QUIET_FROM / QUIET_TO), in the company timezone.
const QUIET_FROM: u32 = 18;
const QUIET_TO: u32 = 8;

/// After the inbox rows are written: push "notification" to each recipient's open tabs. Paused, quiet hours,
/// muted weekends or desktop pop-ups off (Settings → Notifications) still count the item but send it `quiet`
/// (no toast); urgent types (signature requests, direct messages) always pop up.
pub async fn notified(db: &sqlx::PgPool, to: &[String], kind: &str, title: &str, body: Option<&str>, href: &str, actor: Option<&str>) {
    if to.is_empty() { return; }
    use chrono::{Datelike, Timelike};
    let urgent = matches!(kind, "SIGN_REQUEST" | "DM");
    let settings: Vec<(String, Option<chrono::NaiveDateTime>, bool, bool, bool)> = sqlx::query_as(
        r#"select "userId", "pausedUntil", "quietHours", "muteWeekends", "desktopOn" from "NotificationSettings" where "userId" = any($1)"#,
    )
    .bind(to)
    .fetch_all(db)
    .await
    .unwrap_or_default();
    let tz: Option<(String,)> = sqlx::query_as(r#"select timezone from "Company" where id = 'company'"#).fetch_optional(db).await.unwrap_or(None);
    let zone: chrono_tz::Tz = tz.and_then(|t| t.0.parse().ok()).unwrap_or(chrono_tz::Europe::London);
    let local = chrono::Utc::now().with_timezone(&zone);
    let in_quiet = local.hour() >= QUIET_FROM || local.hour() < QUIET_TO;
    let weekend = local.weekday().num_days_from_sunday() == 0 || local.weekday().num_days_from_sunday() == 6;
    let now = crate::util::now();
    let created = crate::chat::iso(now);
    for uid in to {
        let quiet = !urgent
            && settings.iter().find(|s| &s.0 == uid).is_some_and(|s| s.1.is_some_and(|p| p > now) || (s.2 && in_quiet) || (s.3 && weekend) || !s.4);
        to_user(uid, "notification", json!({
            "type": kind, "title": title, "body": body, "href": href, "actorName": actor, "quiet": quiet, "createdAt": created,
        }));
    }
}

// ───────────── Build id (the "new version available" prompt) ─────────────

/// A short hash of the web build's index.html (Trunk puts hashed file names in it), re-read when the file changes.
/// Tabs compare it with the one they loaded with and offer a reload after a deploy.
pub fn build_id() -> String {
    static CACHE: OnceLock<Mutex<(Option<std::time::SystemTime>, String)>> = OnceLock::new();
    let dist = std::env::var("WEB_DIST").unwrap_or_else(|_| "web/dist".into());
    let path = format!("{dist}/index.html");
    let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
    let cache = CACHE.get_or_init(|| Mutex::new((None, String::new())));
    let mut c = cache.lock().unwrap_or_else(|e| e.into_inner());
    if c.1.is_empty() || c.0 != modified {
        use sha2::{Digest, Sha256};
        let bytes = std::fs::read(&path).unwrap_or_default();
        let d = Sha256::digest(&bytes);
        c.1 = d.iter().take(6).map(|b| format!("{b:02x}")).collect();
        c.0 = modified;
    }
    c.1.clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_after_a_cursor_and_resets() {
        let start = since(0).unwrap_err();
        to_user("u-test-1", "notification", json!({ "title": "Hi" }));
        to_room("board:b-test", "board:changed", json!({ "boardId": "b-test" }), Some("u-test-1"));
        let (last, evs) = since(start).unwrap();
        assert!(last >= start + 2);
        assert!(evs.iter().any(|e| e.name == "notification" && matches!(&e.to, To::User(u) if u == "u-test-1")));
        assert!(evs.iter().any(|e| e.name == "board:changed" && e.skip.as_deref() == Some("u-test-1")));
        // A cursor from the future (another server run) starts over.
        assert!(since(last + 10).is_err());
    }

    #[test]
    fn presence_follows_open_polls() {
        let g = Online::start("u-test-online", true);
        assert!(online_ids().contains(&"u-test-online".to_string()));
        drop(g);
        // Still online for a moment after the poll ends (the next one is on its way).
        assert!(online_ids().contains(&"u-test-online".to_string()));
        assert!(Online::start("client-x", false).is_none());
    }
}
