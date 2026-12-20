//! Reading the integration keys the Next.js app saved (src/lib/secrets.ts getSecret()): the value saved in
//! Settings → Integrations & API keys first, then the environment variable of the same name. Saved values are
//! AES-256-GCM blobs "v1|v2.<iv>.<tag>.<ciphertext>" (base64) with the secret's name as associated data, keyed by
//! SECRETS_ENCRYPTION_KEY (v2, 32 bytes base64) or HKDF-SHA256(AUTH_SECRET) (v1). Values are never logged.
//! Read only: saving keys stays in the settings area. Used by the Wise connection; any area may call get_secret().
use aes::cipher::{BlockEncrypt, KeyInit};
use aes::Aes256;
use base64::{engine::general_purpose::STANDARD, Engine};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use subtle::ConstantTimeEq;

const TTL: Duration = Duration::from_secs(30);

type Cache = Option<(Instant, HashMap<String, String>)>;
fn cache() -> &'static Mutex<Cache> {
    static C: OnceLock<Mutex<Cache>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(None))
}

/// Forget the cached values (after a key was saved or removed).
#[allow(dead_code)]
pub fn invalidate() { *cache().lock().unwrap_or_else(|e| e.into_inner()) = None; }

async fn load_all(db: &sqlx::PgPool) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let rows: Vec<(String, String)> = match sqlx::query_as(r#"select name, "valueEnc" from "IntegrationSecret""#).fetch_all(db).await {
        Ok(r) => r,
        Err(_) => { eprintln!("[secrets] database read failed"); return map; }
    };
    for (name, blob) in rows {
        match open(&name, &blob) {
            Some(v) => { map.insert(name, v); }
            None => eprintln!("[secrets] {name} can't be read (was AUTH_SECRET or SECRETS_ENCRYPTION_KEY changed?)"),
        }
    }
    map
}

/// getSecret(): the saved value, else the environment variable of the same name (trimmed), else None.
pub async fn get_secret(db: &sqlx::PgPool, name: &str) -> Option<String> {
    let fresh = cache().lock().unwrap_or_else(|e| e.into_inner()).as_ref().filter(|c| c.0.elapsed() < TTL).map(|c| c.1.get(name).cloned());
    let saved = match fresh {
        Some(v) => v,
        None => {
            let map = load_all(db).await;
            let v = map.get(name).cloned();
            *cache().lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), map));
            v
        }
    };
    saved.filter(|v| !v.is_empty()).or_else(|| std::env::var(name).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty()))
}

// ───────────── Keys and AES-256-GCM with associated data ─────────────

fn hmac256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    let mut m = <Hmac<Sha256> as Mac>::new_from_slice(key).expect("hmac key");
    m.update(msg);
    m.finalize().into_bytes().into()
}
/// crypto.hkdfSync("sha256", AUTH_SECRET, "omnexiar/integration-secrets", "aes-256-gcm/v1", 32).
fn legacy_key() -> Option<[u8; 32]> {
    let s = std::env::var("AUTH_SECRET").ok().filter(|s| s.len() >= 32 && s != "change-me")?;
    let prk = hmac256(b"omnexiar/integration-secrets", s.as_bytes());
    let mut info = b"aes-256-gcm/v1".to_vec();
    info.push(1);
    Some(hmac256(&prk, &info))
}
fn dedicated_key() -> Option<[u8; 32]> {
    let raw = std::env::var("SECRETS_ENCRYPTION_KEY").ok()?;
    STANDARD.decode(raw.trim()).ok()?.try_into().ok()
}

fn open(name: &str, blob: &str) -> Option<String> {
    let mut p = blob.split('.');
    let (v, iv, tag, ct) = (p.next()?, p.next()?, p.next()?, p.next()?);
    if p.next().is_some() { return None; }
    let key = match v { "v2" => dedicated_key()?, "v1" => legacy_key()?, _ => return None };
    let (iv, tag, ct) = (STANDARD.decode(iv).ok()?, STANDARD.decode(tag).ok()?, STANDARD.decode(ct).ok()?);
    if iv.len() != 12 || tag.len() != 16 { return None; }
    String::from_utf8(gcm_open(&key, &iv, name.as_bytes(), &tag, &ct)?).ok()
}

fn gf_mul(x: u128, y: u128) -> u128 {
    const R: u128 = 0xE1 << 120;
    let (mut z, mut v) = (0u128, y);
    for i in 0..128 {
        if (x >> (127 - i)) & 1 == 1 { z ^= v; }
        v = if v & 1 == 1 { (v >> 1) ^ R } else { v >> 1 };
    }
    z
}
fn enc(c: &Aes256, block: [u8; 16]) -> [u8; 16] {
    let mut b = aes::Block::from(block);
    c.encrypt_block(&mut b);
    b.into()
}
fn ghash(h: u128, y: &mut u128, data: &[u8]) {
    for chunk in data.chunks(16) {
        let mut b = [0u8; 16];
        b[..chunk.len()].copy_from_slice(chunk);
        *y = gf_mul(*y ^ u128::from_be_bytes(b), h);
    }
}
fn tag_of(c: &Aes256, j0: [u8; 16], aad: &[u8], ct: &[u8]) -> [u8; 16] {
    let h = u128::from_be_bytes(enc(c, [0; 16]));
    let mut y = 0u128;
    ghash(h, &mut y, aad);
    ghash(h, &mut y, ct);
    y = gf_mul(y ^ (((aad.len() as u128 * 8) << 64) | (ct.len() as u128 * 8)), h);
    (y ^ u128::from_be_bytes(enc(c, j0))).to_be_bytes()
}
fn ctr(c: &Aes256, j0: [u8; 16], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut counter = u32::from_be_bytes([j0[12], j0[13], j0[14], j0[15]]);
    for chunk in data.chunks(16) {
        counter = counter.wrapping_add(1);
        let mut cb = j0;
        cb[12..].copy_from_slice(&counter.to_be_bytes());
        let ks = enc(c, cb);
        out.extend(chunk.iter().zip(ks.iter()).map(|(a, b)| a ^ b));
    }
    out
}
fn gcm_open(key: &[u8; 32], iv: &[u8], aad: &[u8], tag: &[u8], ct: &[u8]) -> Option<Vec<u8>> {
    let c = Aes256::new(key.into());
    let mut j0 = [0u8; 16];
    j0[..12].copy_from_slice(iv);
    j0[15] = 1;
    if !bool::from(tag_of(&c, j0, aad, ct).ct_eq(tag)) { return None; }
    Some(ctr(&c, j0, ct))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn hex(s: &str) -> Vec<u8> { (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect() }
    #[test]
    fn gcm_with_aad_matches_nist_test_case_16() {
        // AES-256 GCM spec test case 16 (96-bit IV, 20 bytes of associated data).
        let key: [u8; 32] = hex("feffe9928665731c6d6a8f9467308308feffe9928665731c6d6a8f9467308308").try_into().unwrap();
        let iv = hex("cafebabefacedbaddecaf888");
        let aad = hex("feedfacedeadbeeffeedfacedeadbeefabaddad2");
        let ct = hex("522dc1f099567d07f47f37a32a84427d643a8cdcbfe5c0c97598a2bd2555d1aa8cb08e48590dbb3da7b08b1056828838c5f61e6393ba7a0abcc9f662");
        let tag = hex("76fc6ece0f4e1768cddf8853bb2d551b");
        let plain = hex("d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a721c3c0c95956809532fcf0e2449a6b525b16aedf5aa0de657ba637b39");
        assert_eq!(gcm_open(&key, &iv, &aad, &tag, &ct), Some(plain));
        assert_eq!(gcm_open(&key, &iv, b"other", &tag, &ct), None);
    }
    #[test]
    fn hkdf_matches_rfc5869_shape() {
        // RFC 5869 test case 1, first 32 bytes of OKM (one HMAC block): T(1) = HMAC(PRK, info || 0x01).
        let prk = hmac256(&hex("000102030405060708090a0b0c"), &hex("0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b"));
        let mut info = hex("f0f1f2f3f4f5f6f7f8f9");
        info.push(1);
        assert_eq!(hmac256(&prk, &info)[..], hex("3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf")[..]);
    }
}
