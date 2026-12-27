//! Reading integration keys (src/lib/secrets.ts getSecret): the value saved in Settings → Integrations & API keys
//! (IntegrationSecret, AES-256-GCM with the secret's name as associated data) first, then the environment variable of
//! the same name. Values are "v2" (key SECRETS_ENCRYPTION_KEY, 32 bytes base64) or "v1" (key HKDF-SHA256 of
//! AUTH_SECRET, salt "omnexiar/integration-secrets", info "aes-256-gcm/v1"). Cached for 30 seconds like the Next app,
//! so a change made in Settings takes effect without a restart. `seal` encrypts a value for saving; nothing here
//! writes to the database or logs a value.
use aes::cipher::{BlockEncrypt, KeyInit};
use aes::Aes256;
use base64::{engine::general_purpose::STANDARD, Engine};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use subtle::ConstantTimeEq;

const TTL: Duration = Duration::from_secs(30);
const RETRY: Duration = Duration::from_secs(5);

struct Cache { at: Instant, ttl: Duration, map: HashMap<String, String> }
static CACHE: Mutex<Option<Cache>> = Mutex::new(None);
static WARNED: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn warn_once(key: &str, msg: &str) {
    let mut w = WARNED.lock().unwrap_or_else(|e| e.into_inner());
    if !w.iter().any(|k| k == key) { w.push(key.to_string()); eprintln!("{msg}"); }
}

/// getSecret(): the saved value, else the environment variable of the same name, else None.
pub async fn get(db: &sqlx::PgPool, name: &str) -> Option<String> {
    let fresh = {
        let c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        c.as_ref().filter(|c| c.at.elapsed() < c.ttl).map(|c| c.map.get(name).cloned())
    };
    let saved = match fresh {
        Some(v) => v,
        None => {
            let loaded = load(db).await;
            let v = loaded.map.get(name).cloned();
            *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some(loaded);
            v
        }
    };
    saved.or_else(|| std::env::var(name).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty()))
}

/// invalidateSecrets(): call after a key is saved or removed so the next read sees it.
pub fn invalidate() { *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = None; }

async fn load(db: &sqlx::PgPool) -> Cache {
    let mut map = HashMap::new();
    match sqlx::query_as::<_, (String, String)>(r#"select name, "valueEnc" from "IntegrationSecret""#).fetch_all(db).await {
        Ok(rows) => {
            for (name, blob) in rows {
                match open(&name, &blob) {
                    Some(v) => { map.insert(name, v); }
                    None => warn_once(&format!("unreadable:{name}"), &format!("[secrets] {name} can't be read (was AUTH_SECRET changed?)")),
                }
            }
            Cache { at: Instant::now(), ttl: TTL, map }
        }
        Err(_) => {
            warn_once("db", "[secrets] database read failed");
            Cache { at: Instant::now(), ttl: RETRY, map }
        }
    }
}

fn hmac256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    let mut m = <Hmac<Sha256> as Mac>::new_from_slice(key).unwrap();
    m.update(msg);
    m.finalize().into_bytes().into()
}

/// HKDF-SHA256 (RFC 5869) for a 32-byte key: one expand block.
fn hkdf32(ikm: &[u8], salt: &[u8], info: &[u8]) -> [u8; 32] {
    let prk = hmac256(salt, ikm);
    let mut t = info.to_vec();
    t.push(1);
    hmac256(&prk, &t)
}

fn legacy_key() -> Option<[u8; 32]> {
    let s = std::env::var("AUTH_SECRET").ok()?;
    if s.len() < 32 || s == "change-me" { return None; }
    Some(hkdf32(s.as_bytes(), b"omnexiar/integration-secrets", b"aes-256-gcm/v1"))
}
fn dedicated_key() -> Option<[u8; 32]> {
    let raw = std::env::var("SECRETS_ENCRYPTION_KEY").ok()?;
    STANDARD.decode(raw.trim()).ok()?.try_into().ok()
}

fn open(name: &str, blob: &str) -> Option<String> {
    let mut p = blob.split('.');
    let (v, iv, tag, ct) = (p.next()?, p.next()?, p.next()?, p.next()?);
    let key = match v { "v1" => legacy_key()?, "v2" => dedicated_key()?, _ => return None };
    let (iv, tag, ct) = (STANDARD.decode(iv).ok()?, STANDARD.decode(tag).ok()?, STANDARD.decode(ct).ok()?);
    if iv.len() != 12 || tag.len() != 16 { return None; }
    String::from_utf8(gcm_open(&key, &iv, name.as_bytes(), &tag, &ct)?).ok()
}

// ---------- AES-256-GCM with associated data (NIST SP 800-38D, 96-bit IV) ----------

fn gf_mul(x: u128, y: u128) -> u128 {
    const R: u128 = 0xE1 << 120;
    let (mut z, mut v) = (0u128, y);
    for i in 0..128 {
        if (x >> (127 - i)) & 1 == 1 { z ^= v; }
        v = if v & 1 == 1 { (v >> 1) ^ R } else { v >> 1 };
    }
    z
}
fn encrypt_block(c: &Aes256, block: [u8; 16]) -> [u8; 16] {
    let mut b = aes::Block::from(block);
    c.encrypt_block(&mut b);
    b.into()
}
fn ghash_blocks(mut y: u128, h: u128, data: &[u8]) -> u128 {
    for chunk in data.chunks(16) {
        let mut b = [0u8; 16];
        b[..chunk.len()].copy_from_slice(chunk);
        y = gf_mul(y ^ u128::from_be_bytes(b), h);
    }
    y
}
fn gcm_tag(c: &Aes256, j0: [u8; 16], aad: &[u8], ct: &[u8]) -> [u8; 16] {
    let h = u128::from_be_bytes(encrypt_block(c, [0; 16]));
    let y = ghash_blocks(ghash_blocks(0, h, aad), h, ct);
    let y = gf_mul(y ^ (((aad.len() as u128 * 8) << 64) | (ct.len() as u128 * 8)), h);
    (y ^ u128::from_be_bytes(encrypt_block(c, j0))).to_be_bytes()
}
fn gcm_ctr(c: &Aes256, j0: [u8; 16], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut counter = u32::from_be_bytes([j0[12], j0[13], j0[14], j0[15]]);
    for chunk in data.chunks(16) {
        counter = counter.wrapping_add(1);
        let mut cb = j0;
        cb[12..].copy_from_slice(&counter.to_be_bytes());
        let ks = encrypt_block(c, cb);
        out.extend(chunk.iter().zip(ks.iter()).map(|(a, b)| a ^ b));
    }
    out
}
/// encryptSecret(): the stored form of `value` — "v2" with SECRETS_ENCRYPTION_KEY when it is set, else "v1" with
/// the AUTH_SECRET-derived key — sealed to the setting's name. None when the server has neither key.
pub fn seal(name: &str, value: &str) -> Option<String> {
    let (v, key) = match dedicated_key() { Some(k) => ("v2", k), None => ("v1", legacy_key()?) };
    let iv: [u8; 12] = rand::random();
    let c = Aes256::new((&key).into());
    let mut j0 = [0u8; 16];
    j0[..12].copy_from_slice(&iv);
    j0[15] = 1;
    let ct = gcm_ctr(&c, j0, value.as_bytes());
    let tag = gcm_tag(&c, j0, name.as_bytes(), &ct);
    Some([v.to_string(), STANDARD.encode(iv), STANDARD.encode(tag), STANDARD.encode(ct)].join("."))
}

fn gcm_open(key: &[u8; 32], iv: &[u8], aad: &[u8], tag: &[u8], ct: &[u8]) -> Option<Vec<u8>> {
    let c = Aes256::new(key.into());
    let mut j0 = [0u8; 16];
    j0[..12].copy_from_slice(iv);
    j0[15] = 1;
    if !bool::from(gcm_tag(&c, j0, aad, ct).ct_eq(tag)) { return None; }
    Some(gcm_ctr(&c, j0, ct))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn hx(s: &str) -> Vec<u8> { (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect() }

    #[test]
    fn hkdf_matches_rfc5869_case_1_prefix() {
        // RFC 5869 A.1 (SHA-256): the first 32 bytes of OKM.
        let okm = hkdf32(&hx("0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b"), &hx("000102030405060708090a0b0c"), &hx("f0f1f2f3f4f5f6f7f8f9"));
        assert_eq!(okm.to_vec(), hx("3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf"));
    }

    #[test]
    fn gcm_with_aad_matches_nist_test_case_16() {
        // gcmEncryptExtIV256 test case 16 (McGrew & Viega): 256-bit key, 96-bit IV, 60-byte text, 20-byte AAD.
        let key: [u8; 32] = hx("feffe9928665731c6d6a8f9467308308feffe9928665731c6d6a8f9467308308").try_into().unwrap();
        let iv = hx("cafebabefacedbaddecaf888");
        let aad = hx("feedfacedeadbeeffeedfacedeadbeefabaddad2");
        let ct = hx("522dc1f099567d07f47f37a32a84427d643a8cdcbfe5c0c97598a2bd2555d1aa8cb08e48590dbb3da7b08b1056828838c5f61e6393ba7a0abcc9f662");
        let tag = hx("76fc6ece0f4e1768cddf8853bb2d551b");
        let plain = gcm_open(&key, &iv, &aad, &tag, &ct).unwrap();
        assert_eq!(plain, hx("d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a721c3c0c95956809532fcf0e2449a6b525b16aedf5aa0de657ba637b39"));
        assert!(gcm_open(&key, &iv, b"other", &tag, &ct).is_none());
    }

    #[test]
    fn seal_then_open_round_trips_and_is_bound_to_the_name() {
        std::env::set_var("AUTH_SECRET", "test-auth-secret-0123456789abcdefghijklmnop");
        let blob = seal("SMTP_URL", "smtps://u:p@smtp.example.com:465").unwrap();
        assert_eq!(open("SMTP_URL", &blob).as_deref(), Some("smtps://u:p@smtp.example.com:465"));
        assert!(open("MAIL_FROM", &blob).is_none());
        assert_ne!(seal("SMTP_URL", "x").unwrap(), seal("SMTP_URL", "x").unwrap());
    }
}
