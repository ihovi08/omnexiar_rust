//! Two-factor sign-in with the secrets the current app saved (src/lib/mfa.ts and src/lib/mfa-crypto.ts):
//! - secrets are AES-256-GCM blobs "v1.<iv>.<tag>.<ciphertext>" (base64), keyed by MFA_ENCRYPTION_KEY (32 bytes,
//!   base64) or, for secrets saved before that key existed, HMAC-SHA256(AUTH_SECRET, "fd-mfa-enc-key-v1");
//! - codes are TOTP: SHA-1, 6 digits, 30 s, one step either side for clock drift;
//! - recovery codes are stored as hex HMAC-SHA256(key, code in lower case without dashes), under either key.
//! Setting up (new secret, QR code, recovery codes) and checking both live here; the screens are in settings_mfa.rs.
use aes::cipher::{BlockEncrypt, KeyInit};
use aes::Aes256;
use base64::{engine::general_purpose::STANDARD, Engine};
use hmac::{Hmac, Mac};
use sha1::Sha1;
use sha2::Sha256;
use subtle::ConstantTimeEq;

/// The keys to try, dedicated key first.
pub struct Keys(Vec<[u8; 32]>);

impl Keys {
    pub fn from_env() -> Keys {
        let mut keys = Vec::new();
        if let Ok(k) = std::env::var("MFA_ENCRYPTION_KEY") {
            let raw = STANDARD.decode(k.trim()).expect("MFA_ENCRYPTION_KEY must be base64");
            keys.push(raw.try_into().expect("MFA_ENCRYPTION_KEY must be 32 bytes, base64-encoded"));
        }
        if let Ok(s) = std::env::var("AUTH_SECRET") {
            if !s.is_empty() { keys.push(legacy_key(&s)); }
        }
        Keys(keys)
    }
    pub fn is_empty(&self) -> bool { self.0.is_empty() }

    /// decryptSecret(): the base32 secret, or None when no key opens it.
    pub fn decrypt(&self, blob: &str) -> Option<String> {
        let mut parts = blob.split('.');
        let (v, iv, tag, ct) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
        if v != "v1" || parts.next().is_some() { return None; }
        let (iv, tag, ct) = (STANDARD.decode(iv).ok()?, STANDARD.decode(tag).ok()?, STANDARD.decode(ct).ok()?);
        if iv.len() != 12 || tag.len() != 16 { return None; }
        self.0.iter().find_map(|k| gcm_open(k, &iv, &tag, &ct)).and_then(|p| String::from_utf8(p).ok())
    }

    /// encryptSecret(): with the dedicated key when there is one, else the AUTH_SECRET-derived key.
    pub fn encrypt(&self, base32: &str) -> Option<String> {
        let key = self.0.first()?;
        let iv: [u8; 12] = rand::random();
        let (ct, tag) = gcm_seal(key, &iv, base32.as_bytes());
        Some(["v1".to_string(), STANDARD.encode(iv), STANDARD.encode(tag), STANDARD.encode(ct)].join("."))
    }

    /// hashRecoveryCode(): how a new recovery code is stored.
    pub fn recovery_hash(&self, code: &str) -> Option<String> {
        let key = self.0.first()?;
        let norm: String = code.trim().to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        Some(hex(&hmac256(key, norm.as_bytes())))
    }

    /// recoveryCodeHashes(): the stored hash of a recovery code under each key.
    pub fn recovery_hashes(&self, code: &str) -> Vec<String> {
        let norm: String = code.trim().to_lowercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        let mut out: Vec<String> = self.0.iter().map(|k| hex(&hmac256(k, norm.as_bytes()))).collect();
        out.dedup();
        out
    }
}

fn legacy_key(auth_secret: &str) -> [u8; 32] { hmac256(auth_secret.as_bytes(), b"fd-mfa-enc-key-v1") }

fn hmac256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    let mut m = <Hmac<Sha256> as Mac>::new_from_slice(key).unwrap();
    m.update(msg);
    m.finalize().into_bytes().into()
}

fn hex(b: &[u8]) -> String { b.iter().map(|x| format!("{x:02x}")).collect() }

// ---------- AES-256-GCM, decrypt and verify only (NIST SP 800-38D, 96-bit IV, no associated data) ----------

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

fn j0(iv: &[u8]) -> [u8; 16] {
    let mut j = [0u8; 16];
    j[..12].copy_from_slice(iv);
    j[15] = 1;
    j
}

/// The tag over a ciphertext: GHASH (no associated data, then the length block) XOR E(K, J0).
fn gcm_tag(c: &Aes256, j0: [u8; 16], ct: &[u8]) -> [u8; 16] {
    let h = u128::from_be_bytes(encrypt_block(c, [0; 16]));
    let mut y = 0u128;
    for chunk in ct.chunks(16) {
        let mut b = [0u8; 16];
        b[..chunk.len()].copy_from_slice(chunk);
        y = gf_mul(y ^ u128::from_be_bytes(b), h);
    }
    y = gf_mul(y ^ (ct.len() as u128 * 8), h);
    (y ^ u128::from_be_bytes(encrypt_block(c, j0))).to_be_bytes()
}

/// CTR from inc32(J0): the same both ways.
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

fn gcm_open(key: &[u8; 32], iv: &[u8], tag: &[u8], ct: &[u8]) -> Option<Vec<u8>> {
    let c = Aes256::new(key.into());
    let j = j0(iv);
    if !bool::from(gcm_tag(&c, j, ct).ct_eq(tag)) { return None; }
    Some(gcm_ctr(&c, j, ct))
}

fn gcm_seal(key: &[u8; 32], iv: &[u8; 12], plain: &[u8]) -> (Vec<u8>, [u8; 16]) {
    let c = Aes256::new(key.into());
    let j = j0(iv);
    let ct = gcm_ctr(&c, j, plain);
    let tag = gcm_tag(&c, j, &ct);
    (ct, tag)
}

// ---------- TOTP ----------

const B32: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

fn base32_encode(data: &[u8]) -> String {
    let (mut acc, mut bits, mut out) = (0u32, 0u32, String::new());
    for &b in data {
        acc = (acc << 8) | b as u32;
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(B32[((acc >> bits) & 31) as usize] as char);
        }
    }
    if bits > 0 { out.push(B32[((acc << (5 - bits)) & 31) as usize] as char); }
    out
}

/// newSecret(): a 160-bit secret (base32) and its otpauth:// address for the authenticator app.
pub fn new_secret(label: &str) -> (String, String) {
    let raw: [u8; 20] = rand::random();
    let base32 = base32_encode(&raw);
    let enc = |s: &str| s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~@".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>();
    let uri = format!("otpauth://totp/Omnexiar:{}?issuer=Omnexiar&secret={base32}&algorithm=SHA1&digits=6&period=30", enc(label));
    (base32, uri)
}

/// The QR code for an otpauth address, as SVG markup (dark #0D0D0D on white, one-module margin).
pub fn qr_svg(uri: &str) -> Option<String> {
    use qrcode::{render::svg, EcLevel, QrCode};
    let code = QrCode::with_error_correction_level(uri.as_bytes(), EcLevel::M).ok()?;
    Some(code.render::<svg::Color>().min_dimensions(220, 220).quiet_zone(true).dark_color(svg::Color("#0D0D0D")).light_color(svg::Color("#FFFFFF")).build())
}

/// newRecoveryCodes(): 10 × "xxxxx-xxxxx" from an alphabet without 0/o/1/l/i.
pub fn new_recovery_codes() -> Vec<String> {
    use rand::Rng;
    const ALPHABET: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";
    let mut rng = rand::rngs::OsRng;
    let mut pick = || (0..5).map(|_| ALPHABET[rng.gen_range(0..ALPHABET.len())] as char).collect::<String>();
    (0..10).map(|_| format!("{}-{}", pick(), pick())).collect()
}

/// A code from the person's authenticator app or one of their recovery codes, each usable once (consumeTotp /
/// consumeRecoveryCode). Some(false): authenticator code; Some(true): recovery code; None: no match.
pub async fn consume_code(db: &sqlx::PgPool, keys: &Keys, uid: &str, code: &str) -> Result<Option<bool>, sqlx::Error> {
    let row: Option<(Option<String>, Option<i32>)> = sqlx::query_as(r#"select "totpSecretEnc", "totpLastStep" from "User" where id = $1"#).bind(uid).fetch_optional(db).await?;
    let Some((secret_enc, last_step)) = row else { return Ok(None) };
    let code: String = code.trim().chars().take(20).collect();
    if let Some(base32) = secret_enc.as_deref().and_then(|b| keys.decrypt(b)) {
        if let Some(step) = verify_totp(&base32, &code, last_step.map(i64::from), chrono::Utc::now().timestamp()) {
            // Each 30 s step works once, even if two requests race.
            let r = sqlx::query(r#"update "User" set "totpLastStep" = $2 where id = $1 and ("totpLastStep" is null or "totpLastStep" < $2)"#)
                .bind(uid).bind(step as i32).execute(db).await?;
            if r.rows_affected() == 1 { return Ok(Some(false)); }
        }
    }
    if looks_like_recovery_code(&code) {
        let r = sqlx::query(r#"update "RecoveryCode" set "usedAt" = $3 where "userId" = $1 and "codeHash" = any($2) and "usedAt" is null"#)
            .bind(uid).bind(keys.recovery_hashes(&code)).bind(crate::util::now()).execute(db).await?;
        if r.rows_affected() == 1 { return Ok(Some(true)); }
    }
    Ok(None)
}

fn base32_decode(s: &str) -> Option<Vec<u8>> {
    const ALPHA: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let (mut bits, mut acc, mut out) = (0u32, 0u64, Vec::new());
    for ch in s.trim().trim_end_matches('=').bytes() {
        let v = ALPHA.iter().position(|&a| a == ch.to_ascii_uppercase())? as u64;
        acc = (acc << 5) | v;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

fn hotp(key: &[u8], counter: u64) -> u32 {
    let mut m = <Hmac<Sha1> as Mac>::new_from_slice(key).unwrap();
    m.update(&counter.to_be_bytes());
    let d = m.finalize().into_bytes();
    let o = (d[19] & 0x0f) as usize;
    let n = u32::from_be_bytes([d[o] & 0x7f, d[o + 1], d[o + 2], d[o + 3]]);
    n % 1_000_000
}

/// verifyTotp(): the accepted 30 s step for a 6-digit code (one step of drift either way), or None.
/// Steps at or below `last_step` were already used.
pub fn verify_totp(base32: &str, code: &str, last_step: Option<i64>, unix_now: i64) -> Option<i64> {
    let token: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    if token.len() != 6 || !token.bytes().all(|b| b.is_ascii_digit()) { return None; }
    let want: u32 = token.parse().ok()?;
    let key = base32_decode(base32)?;
    let now = unix_now.div_euclid(30);
    let step = [now, now - 1, now + 1].into_iter().find(|s| *s >= 0 && bool::from(hotp(&key, *s as u64).ct_eq(&want)))?;
    if last_step.is_some_and(|l| step <= l) { return None; }
    Some(step)
}

/// looksLikeRecoveryCode(): "xxxxx-xxxxx" or "xxxxxxxxxx".
pub fn looks_like_recovery_code(s: &str) -> bool {
    let t = s.trim();
    let alnum = |p: &str| p.len() == 5 && p.bytes().all(|b| b.is_ascii_alphanumeric());
    match t.len() {
        11 => t.as_bytes()[5] == b'-' && alnum(&t[..5]) && alnum(&t[6..]),
        10 => t.bytes().all(|b| b.is_ascii_alphanumeric()),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotp_matches_rfc4226() {
        // RFC 4226 appendix D, secret "12345678901234567890".
        let k = b"12345678901234567890";
        let want = [755224, 287082, 359152, 969429, 338314, 254676, 287922, 162583, 399871, 520489];
        for (i, w) in want.iter().enumerate() { assert_eq!(hotp(k, i as u64), *w); }
    }

    #[test]
    fn totp_drift_and_replay() {
        let secret = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ"; // base32 of the RFC secret
        let t = 59; // RFC 6238: SHA-1 at 59 s is 94287082 → 287082 in 6 digits
        assert_eq!(verify_totp(secret, "287 082", None, t), Some(1));
        assert_eq!(verify_totp(secret, "287082", Some(1), t), None);
        assert_eq!(verify_totp(secret, "287082", None, t + 30), Some(1)); // one step late still works
        assert_eq!(verify_totp(secret, "287082", None, t + 90), None);
        assert_eq!(verify_totp(secret, "28708", None, t), None);
    }

    #[test]
    fn gcm_matches_nist_test_case_14() {
        // AES-256, zero key, zero IV, one zero block (GCM spec test case 14).
        let key = [0u8; 32];
        let ct = [0xce, 0xa7, 0x40, 0x3d, 0x4d, 0x60, 0x6b, 0x6e, 0x07, 0x4e, 0xc5, 0xd3, 0xba, 0xf3, 0x9d, 0x18];
        let tag = [0xd0, 0xd1, 0xc8, 0xa7, 0x99, 0x99, 0x6b, 0xf0, 0x26, 0x5b, 0x98, 0xb5, 0xd4, 0x8a, 0xb9, 0x19];
        assert_eq!(gcm_open(&key, &[0; 12], &tag, &ct), Some(vec![0u8; 16]));
        let mut bad = tag;
        bad[0] ^= 1;
        assert_eq!(gcm_open(&key, &[0; 12], &bad, &ct), None);
    }

    #[test]
    fn gcm_seal_round_trip_and_base32() {
        let key = [9u8; 32];
        let iv = [3u8; 12];
        let (ct, tag) = gcm_seal(&key, &iv, b"JBSWY3DPEHPK3PXP");
        assert_eq!(gcm_open(&key, &iv, &tag, &ct).as_deref(), Some(&b"JBSWY3DPEHPK3PXP"[..]));
        // Test case 14 again, sealing this time.
        let (ct, tag) = gcm_seal(&[0; 32], &[0; 12], &[0; 16]);
        assert_eq!(ct[0], 0xce);
        assert_eq!(tag[0], 0xd0);
        assert_eq!(base32_encode(b"12345678901234567890"), "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ");
        assert_eq!(base32_decode(&base32_encode(&[0xff, 1, 2, 3, 4])).unwrap(), vec![0xff, 1, 2, 3, 4]);
        let codes = new_recovery_codes();
        assert_eq!(codes.len(), 10);
        assert!(codes.iter().all(|c| looks_like_recovery_code(c)));
        assert!(qr_svg(&new_secret("a@b.test").1).unwrap().starts_with("<?xml"));
    }

    #[test]
    fn recovery_code_shape() {
        assert!(looks_like_recovery_code("abcde-23456"));
        assert!(looks_like_recovery_code("ABCDE23456"));
        assert!(!looks_like_recovery_code("123456"));
    }
}
