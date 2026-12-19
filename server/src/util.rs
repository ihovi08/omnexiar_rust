use chrono::{NaiveDateTime, Utc};
use rand::Rng;

/// A collision-resistant id in the same shape Prisma's cuid() produces: "c" + time + counter-free randomness, 25 chars.
pub fn new_id() -> String {
    const ALPHA: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut ts = Utc::now().timestamp_millis() as u64;
    let mut t = Vec::new();
    while ts > 0 {
        t.push(ALPHA[(ts % 36) as usize]);
        ts /= 36;
    }
    t.reverse();
    let mut rng = rand::thread_rng();
    let mut s = String::from("c");
    s.push_str(std::str::from_utf8(&t).unwrap());
    while s.len() < 25 {
        s.push(ALPHA[rng.gen_range(0..36)] as char);
    }
    s
}

/// Prisma stores DateTime as UTC in `timestamp(3) without time zone`.
pub fn now() -> NaiveDateTime {
    let n = Utc::now().naive_utc();
    n - chrono::Duration::nanoseconds(n.and_utc().timestamp_subsec_nanos() as i64 % 1_000_000)
}

pub fn is_hex_color(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit())
}

/// hit() from lib/rate-limit.ts: at most `limit` calls per `window_sec` for a key, kept in memory.
/// Err carries the seconds until the next call is allowed.
pub fn hit(key: &str, limit: usize, window_sec: i64) -> Result<(), i64> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static HITS: OnceLock<Mutex<HashMap<String, Vec<i64>>>> = OnceLock::new();
    let now = Utc::now().timestamp();
    let mut map = HITS.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    if map.len() > 10_000 { map.retain(|_, v| v.last().is_some_and(|t| now - t < window_sec)); }
    let v = map.entry(key.to_string()).or_default();
    v.retain(|t| now - t < window_sec);
    if v.len() >= limit { return Err((v[0] + window_sec - now).max(1)); }
    v.push(now);
    Ok(())
}

/// appUrl(): the public address of this app (links in PDFs and notices).
pub fn app_url() -> String { std::env::var("APP_URL").unwrap_or_else(|_| "http://localhost:4100".into()).trim_end_matches('/').to_string() }
