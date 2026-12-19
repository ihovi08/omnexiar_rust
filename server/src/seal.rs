//! The platform document seal (src/lib/signing/seal.ts) and the independent check of a sealed PDF
//! (src/lib/signing/verify.ts).
//! Production: set SEAL_P12_BASE64 + SEAL_P12_PASSPHRASE to a certificate from an Adobe Approved Trust List (AATL)
//! CA so Acrobat shows a fully trusted signature (the same variables the Next app reads).
//! Development: a self-signed seal is made once in ./.data/ (seal.p12 + seal.pass, like the Next app); the
//! integrity check still works, and Acrobat shows the signer as "unknown" until the certificate is trusted.
use crate::contract_doc::sha256_hex;
use base64::Engine;
use cms::builder::{create_signing_time_attribute, SignedDataBuilder, SignerInfoBuilder};
use cms::cert::{CertificateChoices, IssuerAndSerialNumber};
use cms::signed_data::{EncapsulatedContentInfo, SignerIdentifier};
use der::{Decode, Encode};
use lopdf::{dictionary, Document, Object, ObjectId, StringFormat};
use rsa::pkcs1v15::SigningKey;
use rsa::pkcs8::{DecodePrivateKey, DecodePublicKey, EncodePrivateKey};
use rsa::{Pkcs1v15Sign, RsaPrivateKey, RsaPublicKey};
use serde::Serialize;
use sha2::{Digest, Sha256, Sha384, Sha512};
use std::sync::{Mutex, OnceLock};
use x509_cert::spki::{AlgorithmIdentifierOwned, SubjectPublicKeyInfoOwned};
use x509_cert::Certificate;

pub struct Seal { key: RsaPrivateKey, cert_der: Vec<u8>, pub fingerprint: String, pub subject: String, pub self_signed: bool }

static SEAL: OnceLock<Seal> = OnceLock::new();
static LOADING: Mutex<()> = Mutex::new(());

/// getSeal(): loaded once; a missing or unreadable seal is an error (the contract stays signed-but-unsealed and
/// the owner can retry).
pub fn get() -> Result<&'static Seal, String> {
    if let Some(s) = SEAL.get() { return Ok(s); }
    let _guard = LOADING.lock().map_err(|_| "seal lock")?;
    if let Some(s) = SEAL.get() { return Ok(s); }
    let s = load()?;
    let _ = SEAL.set(s);
    Ok(SEAL.get().unwrap())
}

fn load() -> Result<Seal, String> {
    let (p12, pass) = match std::env::var("SEAL_P12_BASE64").ok().filter(|v| !v.trim().is_empty()) {
        Some(b) => {
            let clean: String = b.chars().filter(|c| !c.is_whitespace()).collect();
            (base64::engine::general_purpose::STANDARD.decode(clean).map_err(|_| "SEAL_P12_BASE64 isn't valid base64")?, std::env::var("SEAL_P12_PASSPHRASE").unwrap_or_default())
        }
        None => {
            let dir = std::path::Path::new(".data");
            let (file, pass_file) = (dir.join("seal.p12"), dir.join("seal.pass"));
            if !file.exists() {
                std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
                let pass = crate::contracts::new_token();
                let p12 = self_signed(&pass)?;
                write_private(&pass_file, pass.as_bytes())?;
                write_private(&file, &p12)?;
            }
            (std::fs::read(&file).map_err(|e| e.to_string())?, std::fs::read_to_string(&pass_file).map_err(|e| e.to_string())?)
        }
    };
    let ks = p12_keystore::KeyStore::from_pkcs12(&p12, &pass).map_err(|e| format!("Couldn't open the seal certificate: {e}"))?;
    let (_, chain) = ks.private_key_chain().ok_or("No private key in the seal certificate")?;
    let cert_der = chain.chain().first().ok_or("No certificate in the seal file")?.as_der().to_vec();
    let key = RsaPrivateKey::from_pkcs8_der(chain.key()).map_err(|_| "The seal key isn't an RSA key")?;
    let cert = Certificate::from_der(&cert_der).map_err(|e| e.to_string())?;
    let self_signed = cert.tbs_certificate.issuer == cert.tbs_certificate.subject;
    Ok(Seal { key, fingerprint: sha256_hex(&cert_der), subject: subject_of(&cert), self_signed, cert_der })
}

fn write_private(path: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    { use std::os::unix::fs::OpenOptionsExt; o.mode(0o600); }
    o.open(path).and_then(|mut f| f.write_all(bytes)).map_err(|e| e.to_string())
}

/// generateSelfSigned(): RSA 2048, "CN=Omnexiar Document Seal, O=ROMBI PIXEL LTD, C=GB", 5 years,
/// digital signature + non-repudiation.
fn self_signed(pass: &str) -> Result<Vec<u8>, String> {
    use rand::RngCore;
    use std::str::FromStr;
    use x509_cert::builder::{Builder, CertificateBuilder, Profile};
    let e = |x: &dyn std::fmt::Display| x.to_string();
    let key = RsaPrivateKey::new(&mut rand::rngs::OsRng, 2048).map_err(|x| e(&x))?;
    let signer = SigningKey::<Sha256>::new(key.clone());
    // RFC 4514 order (reversed when parsed), so the certificate lists CN, O, C like the Next app's.
    let name = x509_cert::name::Name::from_str("C=GB,O=ROMBI PIXEL LTD,CN=Omnexiar Document Seal").map_err(|x| e(&x))?;
    let mut serial = [0u8; 9];
    rand::thread_rng().fill_bytes(&mut serial[1..]);
    serial[0] = 1;
    let validity = x509_cert::time::Validity::from_now(std::time::Duration::from_secs(5 * 365 * 86_400)).map_err(|x| e(&x))?;
    let spki = SubjectPublicKeyInfoOwned::from_key(key.to_public_key()).map_err(|x| e(&x))?;
    let profile = Profile::Leaf { issuer: name.clone(), enable_key_agreement: false, enable_key_encipherment: false };
    let builder = CertificateBuilder::new(profile, x509_cert::serial_number::SerialNumber::new(&serial).map_err(|x| e(&x))?, validity, name, spki, &signer).map_err(|x| e(&x))?;
    let cert = builder.build::<rsa::pkcs1v15::Signature>().map_err(|x| e(&x))?;
    let cert_der = cert.to_der().map_err(|x| e(&x))?;
    let key_der = key.to_pkcs8_der().map_err(|x| e(&x))?;
    let mut ks = p12_keystore::KeyStore::new();
    let id = Sha256::digest(&cert_der)[..20].to_vec();
    let c = p12_keystore::Certificate::from_der(&cert_der).map_err(|x| e(&x))?;
    ks.add_entry("omnexiar document seal", p12_keystore::KeyStoreEntry::PrivateKeyChain(p12_keystore::PrivateKeyChain::new(key_der.as_bytes(), id, [c])));
    ks.writer(pass).write().map_err(|x| e(&x))
}

/// "CN=Omnexiar Document Seal, O=ROMBI PIXEL LTD, C=GB": attributes in the certificate's order (node-forge style).
fn subject_of(cert: &Certificate) -> String {
    let mut parts = vec![];
    for rdn in cert.tbs_certificate.subject.0.iter() {
        for atv in rdn.0.iter() {
            let oid = atv.oid.to_string();
            let short = match oid.as_str() {
                "2.5.4.3" => "CN", "2.5.4.10" => "O", "2.5.4.6" => "C", "2.5.4.11" => "OU", "2.5.4.7" => "L", "2.5.4.8" => "ST",
                "1.2.840.113549.1.9.1" => "E", "2.5.4.5" => "serialNumber", _ => oid.as_str(),
            };
            parts.push(format!("{short}={}", String::from_utf8_lossy(atv.value.value())));
        }
    }
    parts.join(", ")
}

const PLACEHOLDER: i64 = 9_999_999_999;
const SIG_BYTES: usize = 16384;

/// sealPdf(): a PAdES (ETSI.CAdES.detached) signature over the whole file, made with the platform seal.
/// Returns the sealed file and the seal certificate's fingerprint.
pub fn seal_pdf(mut doc: Document, first_page: ObjectId, reason: &str) -> Result<(Vec<u8>, String), String> {
    let seal = get()?;
    let now = chrono::Utc::now();
    let sig = doc.add_object(dictionary! {
        "Type" => "Sig", "Filter" => "Adobe.PPKLite", "SubFilter" => "ETSI.CAdES.detached",
        "ByteRange" => vec![Object::Integer(0), PLACEHOLDER.into(), PLACEHOLDER.into(), PLACEHOLDER.into()],
        "Contents" => Object::String(vec![0; SIG_BYTES], StringFormat::Hexadecimal),
        "Reason" => Object::string_literal(reason),
        "M" => Object::string_literal(now.format("D:%Y%m%d%H%M%SZ").to_string()),
        "ContactInfo" => Object::string_literal(std::env::var("SEAL_CONTACT").unwrap_or_else(|_| "legal@omnexiar.com".into())),
        "Name" => Object::string_literal("Omnexiar Document Seal"),
        "Location" => Object::string_literal("Online"),
    });
    let widget = doc.add_object(dictionary! {
        "Type" => "Annot", "Subtype" => "Widget", "FT" => "Sig", "Rect" => vec![0.into(), 0.into(), 0.into(), 0.into()],
        "V" => sig, "T" => Object::string_literal("Signature1"), "F" => 132, "P" => first_page,
    });
    doc.get_dictionary_mut(first_page).map_err(|e| e.to_string())?.set("Annots", vec![Object::Reference(widget)]);
    doc.catalog_mut().map_err(|e| e.to_string())?.set("AcroForm", dictionary! { "Fields" => vec![Object::Reference(widget)], "SigFlags" => 3 });
    let mut out = Vec::new();
    doc.save_to(&mut out).map_err(|e| e.to_string())?;

    // Patch the byte range and the signature into the placeholders, keeping every offset.
    let tail = format!("{PLACEHOLDER} {PLACEHOLDER} {PLACEHOLDER}]");
    let br_end = find(&out, tail.as_bytes()).ok_or("ByteRange placeholder not found")? + tail.len();
    let br_start = out[..br_end].iter().rposition(|&b| b == b'[').ok_or("ByteRange placeholder not found")?;
    let zeros = vec![b'0'; SIG_BYTES * 2];
    let hex_start = find(&out, &zeros).ok_or("Signature placeholder not found")?;
    let (b, c) = (hex_start - 1, hex_start + SIG_BYTES * 2 + 1);
    if out[b] != b'<' || out[c - 1] != b'>' { return Err("Signature placeholder not found".into()); }
    let d = out.len() - c;
    let mut range = format!("[0 {b} {c} {d}");
    let width = br_end - br_start;
    if range.len() + 1 > width { return Err("ByteRange too long".into()); }
    while range.len() + 1 < width { range.push(' '); }
    range.push(']');
    out[br_start..br_end].copy_from_slice(range.as_bytes());
    let mut h = Sha256::new();
    h.update(&out[..b]);
    h.update(&out[c..]);
    let digest = h.finalize();
    let cms = cms_sign(seal, &digest)?;
    let hex: String = cms.iter().map(|x| format!("{x:02x}")).collect();
    if hex.len() > SIG_BYTES * 2 { return Err("Signature too large for its placeholder".into()); }
    out[hex_start..hex_start + hex.len()].copy_from_slice(hex.as_bytes());
    Ok((out, seal.fingerprint.clone()))
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> { hay.windows(needle.len()).position(|w| w == needle) }

/// CMS SignedData, detached: content type, message digest and signing time are signed; the certificate is included.
fn cms_sign(seal: &Seal, digest: &[u8]) -> Result<Vec<u8>, String> {
    let e = |x: &dyn std::fmt::Display| x.to_string();
    let cert = Certificate::from_der(&seal.cert_der).map_err(|x| e(&x))?;
    let sid = SignerIdentifier::IssuerAndSerialNumber(IssuerAndSerialNumber { issuer: cert.tbs_certificate.issuer.clone(), serial_number: cert.tbs_certificate.serial_number.clone() });
    let alg = AlgorithmIdentifierOwned { oid: der::oid::db::rfc5912::ID_SHA_256, parameters: None };
    let eci = EncapsulatedContentInfo { econtent_type: der::oid::db::rfc5911::ID_DATA, econtent: None };
    let signer = SigningKey::<Sha256>::new(seal.key.clone());
    let mut sib = SignerInfoBuilder::new(&signer, sid, alg.clone(), &eci, Some(digest)).map_err(|x| e(&x))?;
    sib.add_signed_attribute(create_signing_time_attribute().map_err(|x| e(&x))?).map_err(|x| e(&x))?;
    let mut b = SignedDataBuilder::new(&eci);
    b.add_digest_algorithm(alg).map_err(|x| e(&x))?;
    b.add_certificate(CertificateChoices::Certificate(cert)).map_err(|x| e(&x))?;
    b.add_signer_info::<SigningKey<Sha256>, rsa::pkcs1v15::Signature>(sib).map_err(|x| e(&x))?;
    b.build().map_err(|x| e(&x))?.to_der().map_err(|x| e(&x))
}

// ───────────── Checking a sealed PDF (verify.ts) ─────────────

#[derive(Serialize, Default, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    pub has_signature: bool,
    pub integrity: bool,
    pub signature_valid: bool,
    pub covers_whole_file: bool,
    #[serde(skip_serializing_if = "Option::is_none")] pub signer: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")] pub cert_fingerprint: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")] pub cert_valid_to: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")] pub signing_time: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")] pub error: Option<String>,
}

/// One DER element: tag, the whole element and its contents.
struct Tlv<'a> { tag: u8, raw: &'a [u8], body: &'a [u8] }
fn tlv(b: &[u8]) -> Option<(Tlv<'_>, &[u8])> {
    let tag = *b.first()?;
    let l0 = *b.get(1)?;
    let (len, hl) = if l0 < 0x80 { (l0 as usize, 2) } else {
        let k = (l0 & 0x7f) as usize;
        if k == 0 || k > 4 { return None; }
        let mut len = 0usize;
        for i in 0..k { len = (len << 8) | *b.get(2 + i)? as usize; }
        (len, 2 + k)
    };
    let end = hl.checked_add(len)?;
    if end > b.len() { return None; }
    Some((Tlv { tag, raw: &b[..end], body: &b[hl..end] }, &b[end..]))
}
fn kids(mut b: &[u8]) -> Option<Vec<Tlv<'_>>> {
    let mut out = vec![];
    while !b.is_empty() { let (t, rest) = tlv(b)?; out.push(t); b = rest; }
    Some(out)
}

const OID_MESSAGE_DIGEST: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x09, 0x04];
const OID_SIGNING_TIME: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x09, 0x05];
const OID_SHA256: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01];
const OID_SHA384: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x02];
const OID_SHA512: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x03];

fn byte_range(buf: &[u8]) -> Option<Option<[usize; 4]>> {
    let key = b"/ByteRange";
    let idx = buf.windows(key.len()).rposition(|w| w == key)?;
    let s = &buf[idx + key.len()..(idx + 200).min(buf.len())];
    let mut i = 0;
    let ws = |c: u8| c == b' ' || c == b'\n' || c == b'\r' || c == b'\t';
    while i < s.len() && ws(s[i]) { i += 1; }
    if s.get(i) != Some(&b'[') { return Some(None); }
    i += 1;
    let mut v = [0usize; 4];
    for (k, slot) in v.iter_mut().enumerate() {
        let st = i;
        while i < s.len() && ws(s[i]) { i += 1; }
        if k > 0 && i == st { return Some(None); }
        let d0 = i;
        while i < s.len() && s[i].is_ascii_digit() { i += 1; }
        if i == d0 || i - d0 > 15 { return Some(None); }
        *slot = std::str::from_utf8(&s[d0..i]).ok()?.parse().ok()?;
    }
    while i < s.len() && ws(s[i]) { i += 1; }
    if s.get(i) != Some(&b']') { return Some(None); }
    Some(Some(v))
}

fn iso(d: chrono::DateTime<chrono::Utc>) -> String { d.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string() }
fn asn1_time(tag: u8, body: &[u8]) -> Option<String> {
    let s = std::str::from_utf8(body).ok()?.trim_end_matches('Z');
    let full = match tag { 0x17 => { let yy: i32 = s.get(0..2)?.parse().ok()?; format!("{}{s}", if yy >= 50 { "19" } else { "20" }) } 0x18 => s.to_string(), _ => return None };
    let d = chrono::NaiveDateTime::parse_from_str(full.get(0..14)?, "%Y%m%d%H%M%S").ok()?;
    Some(iso(d.and_utc()))
}

/// verifyPdfSignature(): the ByteRange digest, the RSA signature over the signed attributes, whether anything was
/// added after the seal, and the seal certificate's name and fingerprint.
pub fn verify(buf: &[u8]) -> Check {
    let empty = Check::default();
    let Some(range) = byte_range(buf) else { return empty };
    let Some([a, b, c, d]) = range else { return Check { error: Some("Malformed ByteRange".into()), ..empty } };
    // The ByteRange comes from the file: sanity-check it and cap the signature before parsing ASN.1.
    if a != 0 || b == 0 || c <= a + b || c.checked_add(d).map_or(true, |e| e > buf.len()) || c - (a + b) > 70_000 {
        return Check { has_signature: true, error: Some("Malformed or oversized signature".into()), ..empty };
    }
    match parse(buf, b, c, d) {
        Ok(ch) => ch,
        Err(e) => Check { has_signature: true, error: Some(format!("Could not parse signature: {e}")), ..empty },
    }
}

fn parse(buf: &[u8], b: usize, c: usize, d: usize) -> Result<Check, String> {
    let bad = || "invalid signature structure".to_string();
    let hex: Vec<u8> = buf[b + 1..c - 1].iter().copied().filter(|x| x.is_ascii_hexdigit()).collect();
    let der: Vec<u8> = hex.chunks(2).filter(|p| p.len() == 2).map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap()).collect();
    let (ci, _) = tlv(&der).ok_or_else(bad)?;
    let ci_kids = kids(ci.body).ok_or_else(bad)?;
    let explicit = ci_kids.iter().find(|t| t.tag == 0xa0).ok_or_else(bad)?;
    let (sd, _) = tlv(explicit.body).ok_or_else(bad)?;
    let sd_kids = kids(sd.body).ok_or_else(bad)?;
    let cert_raw = sd_kids.iter().find(|t| t.tag == 0xa0).and_then(|t| kids(t.body)).and_then(|k| k.into_iter().find(|x| x.tag == 0x30).map(|x| x.raw));
    let Some(cert_raw) = cert_raw else { return Ok(Check { has_signature: true, error: Some("No certificate embedded".into()), ..Default::default() }) };
    let infos = sd_kids.iter().rev().find(|t| t.tag == 0x31).ok_or_else(bad)?;
    let (si, _) = tlv(infos.body).ok_or_else(bad)?;
    let si_kids = kids(si.body).ok_or_else(bad)?;
    let digest_oid = si_kids.get(2).and_then(|t| kids(t.body)).and_then(|k| k.into_iter().next().map(|x| x.body)).ok_or_else(bad)?;
    let attrs = si_kids.iter().find(|t| t.tag == 0xa0).ok_or_else(bad)?;
    let signature = si_kids.iter().find(|t| t.tag == 0x04).ok_or_else(bad)?.body;

    let (mut message_digest, mut signing_time) = (None, None);
    for attr in kids(attrs.body).ok_or_else(bad)? {
        let parts = kids(attr.body).ok_or_else(bad)?;
        let (Some(oid), Some(set)) = (parts.first(), parts.get(1)) else { continue };
        let Some((val, _)) = tlv(set.body) else { continue };
        if oid.body == OID_MESSAGE_DIGEST { message_digest = Some(val.body.to_vec()); }
        if oid.body == OID_SIGNING_TIME { signing_time = asn1_time(val.tag, val.body); }
    }
    let signed: Vec<u8> = [&buf[..b], &buf[c..c + d]].concat();
    let mut set = attrs.raw.to_vec();
    set[0] = 0x31;
    let (actual, attrs_hash, scheme): (Vec<u8>, Vec<u8>, Option<Pkcs1v15Sign>) = match digest_oid {
        o if o == OID_SHA256 => (Sha256::digest(&signed).to_vec(), Sha256::digest(&set).to_vec(), Some(Pkcs1v15Sign::new::<Sha256>())),
        o if o == OID_SHA384 => (Sha384::digest(&signed).to_vec(), Sha384::digest(&set).to_vec(), Some(Pkcs1v15Sign::new::<Sha384>())),
        o if o == OID_SHA512 => (Sha512::digest(&signed).to_vec(), Sha512::digest(&set).to_vec(), Some(Pkcs1v15Sign::new::<Sha512>())),
        _ => (vec![], vec![], None),
    };
    let integrity = scheme.is_some() && message_digest.as_deref() == Some(actual.as_slice());
    let cert = Certificate::from_der(cert_raw).map_err(|e| e.to_string())?;
    let signature_valid = match (scheme, cert.tbs_certificate.subject_public_key_info.to_der().ok().and_then(|d| RsaPublicKey::from_public_key_der(&d).ok())) {
        (Some(s), Some(pk)) => pk.verify(s, &attrs_hash, signature).is_ok(),
        _ => false,
    };
    let not_after = cert.tbs_certificate.validity.not_after.to_unix_duration().as_secs() as i64;
    Ok(Check {
        has_signature: true, integrity, signature_valid,
        covers_whole_file: c + d == buf.len(),
        signer: Some(subject_of(&cert)),
        cert_fingerprint: Some(sha256_hex(cert_raw)),
        cert_valid_to: chrono::DateTime::from_timestamp(not_after, 0).map(iso),
        signing_time,
        error: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn byte_ranges() {
        assert_eq!(byte_range(b"x /ByteRange [0 10 20 30] y"), Some(Some([0, 10, 20, 30])));
        assert_eq!(byte_range(b"x /ByteRange[0 10 20 30   ]"), Some(Some([0, 10, 20, 30])));
        assert_eq!(byte_range(b"x /ByteRange [0 10 20]"), Some(None));
        assert_eq!(byte_range(b"nothing"), None);
        assert_eq!(asn1_time(0x17, b"261219103000Z").as_deref(), Some("2026-12-19T10:30:00.000Z"));
    }

    /// Seals a one-page PDF with a dev seal made in a temporary folder, then checks it (and that a changed byte
    /// or appended bytes are caught). Writes the file to the temp folder for checking with other tools.
    #[test]
    fn seal_and_verify() {
        use crate::pdf_writer::{Font, Info, Pdf, Rgb};
        let dir = std::env::temp_dir().join("omx-seal-test");
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_current_dir(&dir).unwrap();
        let mut p = Pdf::new(false);
        let pg = p.add_page(false);
        p.text(pg, "Sealed", 56.0, 700.0, 18.0, Font::HelvB, Rgb::b(13, 13, 13));
        let (doc, pages) = p.finish(Info { title: "Test".into(), author: "Omnexiar".into(), subject: "s".into(), created: chrono::Utc::now().naive_utc() });
        let (pdf, fp) = seal_pdf(doc, pages[0], "Executed contract test").unwrap();
        std::fs::write(dir.join("sealed.pdf"), &pdf).unwrap();
        let ch = verify(&pdf);
        assert!(ch.has_signature && ch.integrity && ch.signature_valid && ch.covers_whole_file, "{ch:?}");
        assert_eq!(ch.cert_fingerprint.as_deref(), Some(fp.as_str()));
        assert_eq!(ch.signer.as_deref(), Some("CN=Omnexiar Document Seal, O=ROMBI PIXEL LTD, C=GB"));
        let mut changed = pdf.clone();
        let i = changed.windows(6).position(|w| w == b"/Title").unwrap();
        changed[i + 8] ^= 1;
        assert!(!verify(&changed).integrity);
        let mut more = pdf.clone();
        more.extend_from_slice(b"\n% appended\n");
        assert!(!verify(&more).covers_whole_file);
    }

    /// Against files made by the Next app (omx-pw/nextseal.js): its node-forge seal file opens here, and its
    /// sealed PDF checks out. Run with OMX_NEXT_DIR=<folder> cargo test -- --ignored next_app_files
    #[test]
    #[ignore]
    fn next_app_files() {
        let dir = std::path::PathBuf::from(std::env::var("OMX_NEXT_DIR").unwrap());
        let p12 = std::fs::read(dir.join("next-seal.p12")).unwrap();
        let pass = std::fs::read_to_string(dir.join("next-seal.pass")).unwrap();
        let ks = p12_keystore::KeyStore::from_pkcs12(&p12, &pass).unwrap();
        let (_, chain) = ks.private_key_chain().unwrap();
        RsaPrivateKey::from_pkcs8_der(chain.key()).unwrap();
        let cert = Certificate::from_der(chain.chain()[0].as_der()).unwrap();
        assert_eq!(subject_of(&cert), "CN=Omnexiar Document Seal, O=ROMBI PIXEL LTD, C=GB");
        let ch = verify(&std::fs::read(dir.join("next-sealed.pdf")).unwrap());
        assert!(ch.integrity && ch.signature_valid && ch.covers_whole_file, "{ch:?}");
        assert_eq!(ch.cert_fingerprint.unwrap(), sha256_hex(chain.chain()[0].as_der()));
    }
}
