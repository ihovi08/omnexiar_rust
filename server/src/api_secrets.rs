//! getSecret() from src/lib/secrets.ts, read side only: the value saved in Settings → Integrations & API keys
//! (IntegrationSecret.valueEnc), else the environment variable of the same name. Saved values are
//! "v1|v2.<iv>.<tag>.<ciphertext>" (base64) AES-256-GCM with the secret's name as associated data:
//! v2 keyed by SECRETS_ENCRYPTION_KEY (32 bytes, base64), v1 by HKDF-SHA256(AUTH_SECRET, "omnexiar/integration-secrets",
//! "aes-256-gcm/v1"). The value never leaves the server and is never logged.
use aes::cipher::{BlockEncrypt, KeyInit};
use aes::Aes256;
use base64::{engine::general_purpose::STANDARD, Engine};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use subtle::ConstantTimeEq;

/// The saved value (decrypted), else the trimmed environment variable, else None.
pub async fn get_secret(db: &sqlx::PgPool, name: &str) -> Option<String> {
    let row: Option<String> = sqlx::query_scalar(r#"select "valueEnc" from "IntegrationSecret" where name = $1"#).bind(name).fetch_optional(db).await.ok().flatten();
    if let Some(blob) = row {
        match open(name, &blob) {
            Some(v) => return Some(v),
            None => eprintln!("[secrets] {name} can't be read (was AUTH_SECRET or SECRETS_ENCRYPTION_KEY changed?)"),
        }
    }
    std::env::var(name).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

fn legacy_key() -> Option<[u8; 32]> {
    let s = std::env::var("AUTH_SECRET").ok().filter(|s| s.len() >= 32 && s != "change-me")?;
    Some(hkdf_sha256(s.as_bytes(), b"omnexiar/integration-secrets", b"aes-256-gcm/v1"))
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

/// HKDF-SHA256 (RFC 5869) for a 32-byte output: one expand block.
fn hkdf_sha256(ikm: &[u8], salt: &[u8], info: &[u8]) -> [u8; 32] {
    let mut ex = <Hmac<Sha256> as Mac>::new_from_slice(salt).expect("hmac key");
    ex.update(ikm);
    let prk = ex.finalize().into_bytes();
    let mut exp = <Hmac<Sha256> as Mac>::new_from_slice(&prk).expect("hmac key");
    exp.update(info);
    exp.update(&[1]);
    exp.finalize().into_bytes().into()
}

// ───────────── AES-256-GCM with associated data (NIST SP 800-38D, 96-bit IV) ─────────────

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
fn ghash_into(mut y: u128, h: u128, data: &[u8]) -> u128 {
    for chunk in data.chunks(16) {
        let mut b = [0u8; 16];
        b[..chunk.len()].copy_from_slice(chunk);
        y = gf_mul(y ^ u128::from_be_bytes(b), h);
    }
    y
}
fn gcm_tag(c: &Aes256, j0: [u8; 16], aad: &[u8], ct: &[u8]) -> [u8; 16] {
    let h = u128::from_be_bytes(encrypt_block(c, [0; 16]));
    let y = ghash_into(ghash_into(0, h, aad), h, ct);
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
fn gcm_open(key: &[u8; 32], iv: &[u8], aad: &[u8], tag: &[u8], ct: &[u8]) -> Option<Vec<u8>> {
    let c = Aes256::new(key.into());
    let j = j0(iv);
    if !bool::from(gcm_tag(&c, j, aad, ct).ct_eq(tag)) { return None; }
    Some(gcm_ctr(&c, j, ct))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unhex(s: &str) -> Vec<u8> { (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect() }

    #[test]
    fn gcm_with_aad_matches_nist_test_case_16() {
        let key: [u8; 32] = unhex("feffe9928665731c6d6a8f9467308308feffe9928665731c6d6a8f9467308308").try_into().unwrap();
        let iv = unhex("cafebabefacedbaddecaf888");
        let aad = unhex("feedfacedeadbeeffeedfacedeadbeefabaddad2");
        let ct = unhex("522dc1f099567d07f47f37a32a84427d643a8cdcbfe5c0c97598a2bd2555d1aa8cb08e48590dbb3da7b08b1056828838c5f61e6393ba7a0abcc9f662");
        let tag = unhex("76fc6ece0f4e1768cddf8853bb2d551b");
        let plain = unhex("d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a721c3c0c95956809532fcf0e2449a6b525b16aedf5aa0de657ba637b39");
        assert_eq!(gcm_open(&key, &iv, &aad, &tag, &ct), Some(plain));
        assert_eq!(gcm_open(&key, &iv, b"other", &tag, &ct), None);
    }

    #[test]
    fn hkdf_matches_rfc5869_case_1_prefix() {
        let ikm = [0x0bu8; 22];
        let salt = unhex("000102030405060708090a0b0c");
        let info = unhex("f0f1f2f3f4f5f6f7f8f9");
        let okm = unhex("3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf");
        assert_eq!(hkdf_sha256(&ikm, &salt, &info).to_vec(), okm);
    }
}
