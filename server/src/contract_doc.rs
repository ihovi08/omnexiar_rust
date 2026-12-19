//! The contract document, as people read, hash and sign it. Ports of src/lib/contracts/richtext.ts (the stored
//! syntax), src/lib/contracts/terms.ts (contract types, terms, schedule), src/lib/templates.ts ({{variables}}) and
//! the hashes in src/lib/signing/audit.ts. Output must match the Next app character for character: the document hash
//! of a sent contract covers `contract_document().full`, and either app must be able to check the other's hashes.
use sha2::{Digest, Sha256};

pub fn sha256_hex(b: &[u8]) -> String { Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect() }

/// documentHash(title, body) — sha256 of "title\n\nbody".
pub fn document_hash(title: &str, full: &str) -> String { sha256_hex(format!("{title}\n\n{full}").as_bytes()) }

pub use crate::contract_text::*;

// ───────────── Audit chain (signing/audit.ts) ─────────────

pub const GENESIS: &str = "0000000000000000000000000000000000000000000000000000000000000000";

/// eventHash: sha256 of prevHash|contractId|seq|action|actor|detail|ip|userAgent|createdAt.toISOString().
#[allow(clippy::too_many_arguments)]
pub fn event_hash(prev: &str, contract_id: &str, seq: i32, action: &str, actor: &str, detail: Option<&str>, ip: Option<&str>, ua: Option<&str>, created: chrono::NaiveDateTime) -> String {
    let line = [prev, contract_id, &seq.to_string(), action, actor, detail.unwrap_or(""), ip.unwrap_or(""), ua.unwrap_or(""), &created.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()].join("|");
    sha256_hex(line.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inline_marks() {
        let s = parse_inline("a **b** *i* __u__ \\* x*");
        assert_eq!(span_text(&s), "a b i u * x*");
        assert!(s.iter().any(|x| x.b && x.text == "b"));
        assert!(s.iter().any(|x| x.i && x.text == "i"));
        assert!(s.iter().any(|x| x.u && x.text == "u"));
    }
    #[test]
    fn money_and_dates() {
        assert_eq!(money(123456750, "GBP"), "£1,234,567.50");
        assert_eq!(money(120000, "USD"), "US$1,200");
        assert_eq!(fmt_due("2026-09-05"), "5 Sept 2026");
    }
    #[test]
    fn variables() {
        let v = vec![("a".to_string(), "X\n{{b}}".to_string())];
        assert_eq!(fill_variables("{{ a }} {{b}} {{1x}}", &v), "X b {{b}} {{1x}}");
        assert_eq!(template_variables("{{a}} {{ b.c }} {{a}}"), vec!["a", "b.c"]);
    }
}
