//! Pure rules for matching money received in Wise to invoices, and for reading Wise webhooks (src/lib/wise-match.ts).
//! No database or network here, so the tests below exercise every case.
use crate::finance_math::money;
use base64::{engine::general_purpose::STANDARD, Engine};
use chrono::NaiveDateTime;
use serde_json::Value;
use unicode_normalization::UnicodeNormalization;

// ───────────── Webhook signatures ─────────────
// Wise signs every webhook body with RSA + SHA256 and sends the base64 signature in X-Signature-SHA256. These are
// Wise's published public keys: https://docs.wise.com/guides/developer/webhooks/event-handling
pub const WISE_WEBHOOK_KEY_PRODUCTION: &str = "-----BEGIN PUBLIC KEY-----
MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAvO8vXV+JksBzZAY6GhSO
XdoTCfhXaaiZ+qAbtaDBiu2AGkGVpmEygFmWP4Li9m5+Ni85BhVvZOodM9epgW3F
bA5Q1SexvAF1PPjX4JpMstak/QhAgl1qMSqEevL8cmUeTgcMuVWCJmlge9h7B1CS
D4rtlimGZozG39rUBDg6Qt2K+P4wBfLblL0k4C4YUdLnpGYEDIth+i8XsRpFlogx
CAFyH9+knYsDbR43UJ9shtc42Ybd40Afihj8KnYKXzchyQ42aC8aZ/h5hyZ28yVy
Oj3Vos0VdBIs/gAyJ/4yyQFCXYte64I7ssrlbGRaco4nKF3HmaNhxwyKyJafz19e
HwIDAQAB
-----END PUBLIC KEY-----";
pub const WISE_WEBHOOK_KEY_SANDBOX: &str = "-----BEGIN PUBLIC KEY-----
MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAwpb91cEYuyJNQepZAVfP
ZIlPZfNUefH+n6w9SW3fykqKu938cR7WadQv87oF2VuT+fDt7kqeRziTmPSUhqPU
ys/V2Q1rlfJuXbE+Gga37t7zwd0egQ+KyOEHQOpcTwKmtZ81ieGHynAQzsn1We3j
wt760MsCPJ7GMT141ByQM+yW1Bx+4SG3IGjXWyqOWrcXsxAvIXkpUD/jK/L958Cg
nZEgz0BSEh0QxYLITnW1lLokSx/dTianWPFEhMC9BgijempgNXHNfcVirg1lPSyg
z7KqoKUN0oHqWLr2U1A+7kqrl6O2nx3CKs1bj1hToT1+p4kcMoHXA7kA+VBLUpEs
VwIDAQAB
-----END PUBLIC KEY-----";

/// The key webhooks must be signed with. Tests only: while WISE_TEST_BASE points at a local fake Wise, the PEM public
/// key in the file WISE_TEST_WEBHOOK_KEY_FILE replaces Wise's (the fake signs with its own key pair).
pub fn webhook_key(sandbox: bool) -> String {
    if crate::wise_api::test_base().is_some() {
        if let Some(pem) = std::env::var("WISE_TEST_WEBHOOK_KEY_FILE").ok().and_then(|f| std::fs::read_to_string(f).ok()) { return pem; }
    }
    (if sandbox { WISE_WEBHOOK_KEY_SANDBOX } else { WISE_WEBHOOK_KEY_PRODUCTION }).to_string()
}

/// verifyWiseSignature(): true only when `sig_b64` is an RSA-SHA256 (PKCS#1 v1.5) signature of exactly these bytes.
pub fn verify_signature(body: &[u8], sig_b64: Option<&str>, public_pem: &str) -> bool {
    use rsa::pkcs8::DecodePublicKey;
    use rsa::signature::Verifier;
    let Some(sig) = sig_b64 else { return false };
    if sig.is_empty() || sig.len() > 1024 || !sig.bytes().all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b) || b.is_ascii_whitespace()) { return false; }
    let clean: String = sig.chars().filter(|c| !c.is_whitespace()).collect();
    let (Ok(bytes), Ok(key)) = (STANDARD.decode(clean), rsa::RsaPublicKey::from_public_key_pem(public_pem.trim())) else { return false };
    let Ok(s) = rsa::pkcs1v15::Signature::try_from(bytes.as_slice()) else { return false };
    rsa::pkcs1v15::VerifyingKey::<sha2::Sha256>::new(key).verify(body, &s).is_ok()
}

// ───────────── Events → credits ─────────────

/// Money in, as Omnexiar stores it (WisePayment).
#[derive(Debug, Clone, PartialEq)]
pub struct Credit {
    pub wise_id: String,
    pub source: &'static str,
    pub amount_cents: i64,
    pub currency: String,
    pub reference: Option<String>,
    pub sender_name: Option<String>,
    pub received_at: NaiveDateTime,
}

/// What a balances#update (or legacy balances#credit) event says about a credit.
#[derive(Debug, Clone, PartialEq)]
pub struct BalanceEvent {
    pub wise_id: String,
    pub amount_cents: i64,
    pub currency: String,
    pub received_at: NaiveDateTime,
    pub profile_id: Option<i64>,
    pub balance_id: Option<i64>,
    pub transfer_reference: Option<String>,
}

// Credits that are money moving inside the account, not a client paying: never matched to invoices.
const INTERNAL_CHANNEL: [&str; 9] = ["CONVERSION", "CROSS_BALANCE", "INTERBALANCE", "INTEREST", "CASHBACK", "CARD", "REFUND", "REWARD", "ADJUSTMENT"];
const NOT_A_PAYMENT: [&str; 11] = ["CARD", "CASHBACK", "ASSETS", "INTEREST", "FEE", "INTERBALANCE", "CONVERSION", "DIRECT_DEBIT", "REWARD", "REFUND", "ACCRUAL"];
fn has_any(s: &str, words: &[&str]) -> bool { let u = s.to_uppercase(); words.iter().any(|w| u.contains(w)) }

/// Math.round(v * 100) for a finite number.
fn to_cents(v: &Value) -> Option<i64> { v.as_f64().filter(|f| f.is_finite()).map(|f| (f * 100.0 + 0.5).floor() as i64) }
/// str(): trimmed, at most `n` characters, None when empty.
fn str_of(v: &Value, n: usize) -> Option<String> {
    v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(|s| s.chars().take(n).collect())
}
/// new Date(s) for the ISO strings Wise sends, as UTC.
pub fn parse_time(s: &str) -> Option<NaiveDateTime> {
    let s = s.trim();
    if let Ok(t) = chrono::DateTime::parse_from_rfc3339(s) { return Some(t.naive_utc()); }
    for f in ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%dT%H:%M"] {
        if let Ok(t) = NaiveDateTime::parse_from_str(s, f) { return Some(t); }
    }
    chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok().and_then(|d| d.and_hms_opt(0, 0, 0))
}

pub fn parse_balance_event(p: &Value) -> Option<BalanceEvent> {
    let et = p["event_type"].as_str()?;
    if et != "balances#update" && et != "balances#credit" { return None; }
    let d = &p["data"];
    let tt = match &d["transaction_type"] { Value::String(s) => s.to_lowercase(), Value::Null => String::new(), v => v.to_string().to_lowercase() };
    if tt != "credit" { return None; }
    if d["channel_name"].as_str().is_some_and(|c| has_any(c, &INTERNAL_CHANNEL)) { return None; }
    let amount = to_cents(&d["amount"]).filter(|a| *a > 0)?;
    let currency = str_of(&d["currency"], 3)?.to_uppercase();
    if currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_uppercase()) { return None; }
    let at = parse_time(d["occurred_at"].as_str().unwrap_or(""))?;
    let res = &d["resource"];
    let reference = str_of(&d["transfer_reference"], 64);
    let step = match &d["step_id"] { Value::Number(n) => Some(n.to_string()), Value::String(s) => Some(s.clone()), _ => None };
    let wise_id = reference.clone().or_else(|| step.map(|s| format!("STEP-{s}")))
        .unwrap_or_else(|| format!("{currency}-{amount}-{}", crate::wise_api::iso_z(at)));
    Some(BalanceEvent {
        wise_id, amount_cents: amount, currency, received_at: at,
        profile_id: res["profile_id"].as_i64(),
        balance_id: d["balance_id"].as_i64().or_else(|| res["id"].as_i64()),
        transfer_reference: reference,
    })
}

/// Incoming client payments from a balance statement (bank deposits and Wise-to-Wise transfers).
pub fn credits_from_statement(lines: &[Value]) -> Vec<Credit> {
    let mut out = vec![];
    for l in lines {
        let kind = l["details"]["type"].as_str().unwrap_or("");
        if l["type"].as_str() != Some("CREDIT") || !["DEPOSIT", "TRANSFER"].contains(&kind) { continue; }
        let Some(amount) = to_cents(&l["amount"]["value"]).filter(|a| *a > 0) else { continue };
        let Some(r) = l["referenceNumber"].as_str().filter(|r| !r.is_empty()) else { continue };
        let Some(at) = l["date"].as_str().and_then(parse_time) else { continue };
        out.push(Credit {
            wise_id: r.chars().take(64).collect(), source: "STATEMENT", amount_cents: amount, currency: l["amount"]["currency"].as_str().unwrap_or("").to_uppercase(),
            reference: str_of(&l["details"]["paymentReference"], 140), sender_name: str_of(&l["details"]["senderName"], 120), received_at: at,
        });
    }
    out
}

// ───────────── Matching ─────────────

/// Does the payment reference contain this invoice number? Case-insensitive; spaces, dashes, dots, slashes and
/// underscores between characters are ignored, but the number must stand on its own (INV-2026-01 is not found inside
/// INV-2026-014).
pub fn reference_has(reference: &str, number: &str) -> bool {
    let want: Vec<char> = number.to_uppercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    if want.len() < 3 { return false; }
    let r: Vec<char> = reference.to_uppercase().chars().collect();
    let sep = |c: char| c.is_whitespace() || "-_./".contains(c);
    let alnum = |c: char| c.is_ascii_alphanumeric();
    'start: for i in 0..r.len() {
        if r[i] != want[0] || (i > 0 && alnum(r[i - 1])) { continue; }
        let mut j = i + 1;
        for &w in &want[1..] {
            while j < r.len() && sep(r[j]) { j += 1; }
            if j >= r.len() || r[j] != w { continue 'start; }
            j += 1;
        }
        if j < r.len() && r[j].is_ascii_digit() { continue; }
        return true;
    }
    false
}

/// Invoice numbers (from `numbers`) that appear in a payment reference.
pub fn invoice_numbers_in(reference: Option<&str>, numbers: &[String]) -> Vec<String> {
    match reference { Some(r) => numbers.iter().filter(|n| reference_has(r, n)).cloned().collect(), None => vec![] }
}

#[derive(Debug, Clone)]
pub struct Candidate { pub id: String, pub number: String, pub status: String, pub currency: String, pub auto_mark_paid: bool, pub balance_cents: i64 }
#[derive(Debug, Clone, PartialEq)]
pub enum MatchResult {
    Ok { invoice_id: String, number: String, amount_cents: i64, full: bool },
    No { reason: String, invoice_id: Option<String> },
}

/// matchCredit(): never guesses. Anything but one sent invoice, with matching on, in the same currency, with at least
/// this much still due, is left to check.
pub fn match_credit(amount_cents: i64, currency: &str, reference: Option<&str>, found: &[Candidate]) -> MatchResult {
    let no = |reason: String, id: Option<&str>| MatchResult::No { reason, invoice_id: id.map(String::from) };
    if reference.is_none() { return no("Wise didn’t share the payment reference".into(), None); }
    if found.is_empty() { return no("No invoice number in the reference".into(), None); }
    if found.len() > 1 { return no(format!("More than one invoice in the reference ({})", found.iter().map(|f| f.number.as_str()).collect::<Vec<_>>().join(", ")), None); }
    let inv = &found[0];
    let id = Some(inv.id.as_str());
    let n = &inv.number;
    match inv.status.as_str() {
        "PAID" => return no(format!("{n} is already paid"), id),
        "VOID" => return no(format!("{n} was voided"), id),
        "SENT" => {}
        _ => return no(format!("{n} hasn’t been sent yet"), id),
    }
    if !inv.auto_mark_paid { return no(format!("Automatic matching is off for {n}"), id); }
    if currency != inv.currency { return no(format!("Paid in {currency}, {n} is in {}", inv.currency), id); }
    if inv.balance_cents <= 0 { return no(format!("Nothing left to pay on {n}"), id); }
    if amount_cents > inv.balance_cents {
        return no(format!("{} is more than the {} still due on {n}", money(amount_cents, currency, true), money(inv.balance_cents, &inv.currency, true)), id);
    }
    MatchResult::Ok { invoice_id: inv.id.clone(), number: n.clone(), amount_cents, full: amount_cents == inv.balance_cents }
}

// ───────────── Activities (who paid, when statements aren't readable) ─────────────

#[derive(Debug, Clone, PartialEq)]
pub struct ActivityCredit { pub resource_id: String, pub amount_cents: i64, pub currency: String, pub sender_name: Option<String>, pub at: NaiveDateTime }

fn strip_tags(s: &str) -> String {
    let mut out = String::new();
    let mut tag = false;
    for c in s.chars() {
        match c { '<' => tag = true, '>' if tag => tag = false, _ if !tag => out.push(c), _ => {} }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// "+ 1,000 EUR" → (100000, "EUR") for money in; None for money out or anything unreadable.
pub fn parse_activity_amount(s: &str) -> Option<(i64, String)> {
    let t = strip_tags(s);
    let rest = t.strip_prefix('+')?.trim_start();
    if rest.len() < 4 { return None; }
    let (num, cur) = rest.split_at(rest.len() - 3);
    if !cur.bytes().all(|b| b.is_ascii_uppercase()) { return None; }
    let num = num.trim_end();
    if num.is_empty() || !num.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ',' || c.is_whitespace()) { return None; }
    let n: f64 = num.chars().filter(|c| *c != ',' && !c.is_whitespace()).collect::<String>().parse().ok()?;
    (n.is_finite() && n > 0.0).then(|| (((n * 100.0) + 0.5).floor() as i64, cur.to_string()))
}

/// Incoming payments from Wise's activity list (GET /v1/profiles/{id}/activities).
pub fn credits_from_activities(acts: &[Value]) -> Vec<ActivityCredit> {
    let mut out = vec![];
    for a in acts {
        let Some(kind) = a["type"].as_str().filter(|k| !k.is_empty()) else { continue };
        if has_any(kind, &NOT_A_PAYMENT) { continue; }
        if a["status"].as_str().is_some_and(|s| !s.is_empty() && s != "COMPLETED") { continue; }
        let Some((cents, currency)) = a["primaryAmount"].as_str().and_then(parse_activity_amount) else { continue };
        let Some(at) = a["createdOn"].as_str().and_then(parse_time) else { continue };
        let id = match &a["resource"]["id"] { Value::String(s) => s.clone(), Value::Number(n) => n.to_string(), _ => continue };
        let name: String = strip_tags(a["title"].as_str().unwrap_or("")).chars().take(120).collect();
        out.push(ActivityCredit { resource_id: id.chars().take(40).collect(), amount_cents: cents, currency, sender_name: Some(name).filter(|n| !n.is_empty()), at });
    }
    out
}

const SUFFIX: [&str; 17] = ["ltd", "limited", "llc", "llp", "inc", "plc", "gmbh", "co", "corp", "company", "the", "and", "sa", "bv", "ag", "sl", "srl"];
fn words(s: &str) -> Vec<String> {
    let clean: String = s.to_lowercase().nfkd().map(|c| if c.is_alphanumeric() && !unicode_normalization::char::is_combining_mark(c) { c } else { ' ' }).collect();
    clean.split_whitespace().filter(|w| w.encode_utf16().count() >= 2 && !SUFFIX.contains(w)).map(String::from).collect()
}

/// Could this payer be this client (or one of its people)? Every meaningful word of one name is in the other, with at
/// least one word of 3+ letters.
pub fn payer_matches(sender: Option<&str>, names: &[Option<&str>]) -> bool {
    let Some(sender) = sender else { return false };
    let s = words(sender);
    if s.is_empty() { return false; }
    names.iter().any(|n| {
        let c = n.map(words).unwrap_or_default();
        if c.is_empty() { return false; }
        let (small, big) = if c.len() <= s.len() { (&c, &s) } else { (&s, &c) };
        small.iter().any(|w| w.encode_utf16().count() >= 3) && small.iter().all(|w| big.contains(w))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn cand(status: &str, cur: &str, bal: i64, auto: bool) -> Candidate {
        Candidate { id: "i1".into(), number: "INV-2026-014".into(), status: status.into(), currency: cur.into(), auto_mark_paid: auto, balance_cents: bal }
    }

    #[test]
    fn references() {
        assert!(reference_has("Payment for inv 2026 014", "INV-2026-014"));
        assert!(reference_has("INV2026-014", "INV-2026-014"));
        assert!(reference_has("inv.2026/014 thanks", "INV-2026-014"));
        assert!(!reference_has("INV-2026-0145", "INV-2026-014"));
        assert!(!reference_has("XINV-2026-014", "INV-2026-014"));
        assert!(!reference_has("INV-2026-014", "INV-2026-01"));
        assert!(reference_has("INV-2026-014A", "INV-2026-014"));
        assert!(!reference_has("anything", "AB"));
        let nums = vec!["INV-2026-014".to_string(), "INV-2026-015".to_string()];
        assert_eq!(invoice_numbers_in(Some("INV-2026-014 and INV 2026 015"), &nums).len(), 2);
        assert!(invoice_numbers_in(None, &nums).is_empty());
    }

    #[test]
    fn matching_never_guesses() {
        let c = |r: MatchResult| match r { MatchResult::No { reason, .. } => reason, MatchResult::Ok { .. } => "ok".into() };
        assert_eq!(c(match_credit(100, "GBP", None, &[])), "Wise didn’t share the payment reference");
        assert_eq!(c(match_credit(100, "GBP", Some("x"), &[])), "No invoice number in the reference");
        let mut two = vec![cand("SENT", "GBP", 100, true), cand("SENT", "GBP", 100, true)];
        two[1].number = "INV-2".into();
        assert_eq!(c(match_credit(100, "GBP", Some("x"), &two)), "More than one invoice in the reference (INV-2026-014, INV-2)");
        assert_eq!(c(match_credit(100, "GBP", Some("x"), &[cand("PAID", "GBP", 0, true)])), "INV-2026-014 is already paid");
        assert_eq!(c(match_credit(100, "GBP", Some("x"), &[cand("VOID", "GBP", 0, true)])), "INV-2026-014 was voided");
        assert_eq!(c(match_credit(100, "GBP", Some("x"), &[cand("DRAFT", "GBP", 100, true)])), "INV-2026-014 hasn’t been sent yet");
        assert_eq!(c(match_credit(100, "GBP", Some("x"), &[cand("SENT", "GBP", 100, false)])), "Automatic matching is off for INV-2026-014");
        assert_eq!(c(match_credit(100, "EUR", Some("x"), &[cand("SENT", "GBP", 100, true)])), "Paid in EUR, INV-2026-014 is in GBP");
        assert_eq!(c(match_credit(100, "GBP", Some("x"), &[cand("SENT", "GBP", 0, true)])), "Nothing left to pay on INV-2026-014");
        assert_eq!(c(match_credit(20000, "GBP", Some("x"), &[cand("SENT", "GBP", 10000, true)])), "£200.00 is more than the £100.00 still due on INV-2026-014");
        assert_eq!(match_credit(10000, "GBP", Some("x"), &[cand("SENT", "GBP", 10000, true)]), MatchResult::Ok { invoice_id: "i1".into(), number: "INV-2026-014".into(), amount_cents: 10000, full: true });
        assert!(matches!(match_credit(4000, "GBP", Some("x"), &[cand("SENT", "GBP", 10000, true)]), MatchResult::Ok { full: false, .. }));
    }

    #[test]
    fn balance_events() {
        let ev = json!({ "event_type": "balances#update", "data": { "resource": { "id": 2, "profile_id": 101, "type": "balance-account" }, "amount": 1500.5,
            "balance_id": 201, "currency": "gbp", "transaction_type": "credit", "occurred_at": "2026-12-01T10:00:00Z", "transfer_reference": "BNK-123", "channel_name": "BANK_TRANSFER" } });
        let e = parse_balance_event(&ev).unwrap();
        assert_eq!((e.wise_id.as_str(), e.amount_cents, e.currency.as_str(), e.profile_id, e.balance_id), ("BNK-123", 150050, "GBP", Some(101), Some(201)));
        let mut debit = ev.clone();
        debit["data"]["transaction_type"] = json!("debit");
        assert!(parse_balance_event(&debit).is_none());
        let mut conv = ev.clone();
        conv["data"]["channel_name"] = json!("CONVERSION");
        assert!(parse_balance_event(&conv).is_none());
        let mut step = ev.clone();
        step["data"]["transfer_reference"] = Value::Null;
        step["data"]["step_id"] = json!(77);
        assert_eq!(parse_balance_event(&step).unwrap().wise_id, "STEP-77");
        assert!(parse_balance_event(&json!({ "event_type": "transfers#state-change" })).is_none());
    }

    #[test]
    fn statements_and_activities() {
        let lines = vec![
            json!({ "type": "CREDIT", "date": "2026-12-01T09:00:00Z", "amount": { "value": 250.0, "currency": "EUR" }, "details": { "type": "DEPOSIT", "senderName": "VONT AB", "paymentReference": "INV-2026-014" }, "referenceNumber": "BNK-9" }),
            json!({ "type": "DEBIT", "date": "2026-12-01T09:00:00Z", "amount": { "value": -5.0, "currency": "EUR" }, "details": { "type": "CARD" }, "referenceNumber": "CARD-1" }),
            json!({ "type": "CREDIT", "date": "2026-12-01T09:00:00Z", "amount": { "value": 5.0, "currency": "EUR" }, "details": { "type": "CONVERSION" }, "referenceNumber": "C-1" }),
        ];
        let c = credits_from_statement(&lines);
        assert_eq!(c.len(), 1);
        assert_eq!((c[0].wise_id.as_str(), c[0].amount_cents, c[0].reference.as_deref(), c[0].sender_name.as_deref()), ("BNK-9", 25000, Some("INV-2026-014"), Some("VONT AB")));
        assert_eq!(parse_activity_amount("<positive>+ 1,000.50 EUR</positive>"), Some((100050, "EUR".into())));
        assert_eq!(parse_activity_amount("- 10 EUR"), None);
        assert_eq!(parse_activity_amount("+ abc EUR"), None);
        let acts = vec![
            json!({ "type": "TRANSFER", "title": "<strong>Northwind Studio Ltd</strong>", "primaryAmount": "+ 1,200 GBP", "status": "COMPLETED", "createdOn": "2026-12-01T10:00:00.000Z", "resource": { "type": "TRANSFER", "id": 555 } }),
            json!({ "type": "CARD_PAYMENT", "title": "Shop", "primaryAmount": "+ 12 GBP", "createdOn": "2026-12-01T10:00:00Z", "resource": { "id": 1 } }),
        ];
        let a = credits_from_activities(&acts);
        assert_eq!(a.len(), 1);
        assert_eq!((a[0].resource_id.as_str(), a[0].amount_cents, a[0].sender_name.as_deref()), ("555", 120000, Some("Northwind Studio Ltd")));
    }

    #[test]
    fn payers() {
        assert!(payer_matches(Some("NORTHWIND STUDIO"), &[Some("Northwind Studio Ltd")]));
        assert!(payer_matches(Some("Elena Park"), &[None, Some("Elena Park")]));
        // Like Next (NFKD, then marks become spaces): "José" ~ "Jose", but "García" splits into "garci a".
        assert!(payer_matches(Some("José Moreno"), &[Some("Jose Moreno")]));
        assert!(!payer_matches(Some("José García"), &[Some("Jose Garcia")]));
        assert!(!payer_matches(Some("Northwind"), &[Some("Southwind Studio")]));
        assert!(!payer_matches(Some("Ltd"), &[Some("Ltd")]));
        assert!(!payer_matches(None, &[Some("A")]));
    }

    #[test]
    fn signatures() {
        use rsa::pkcs8::{EncodePublicKey, LineEnding};
        use rsa::signature::{SignatureEncoding, Signer};
        let mut rng = rand::thread_rng();
        let key = rsa::RsaPrivateKey::new(&mut rng, 1024).unwrap();
        let pem = key.to_public_key().to_public_key_pem(LineEnding::LF).unwrap();
        let body = br#"{"event_type":"balances#update"}"#;
        let sig = STANDARD.encode(rsa::pkcs1v15::SigningKey::<sha2::Sha256>::new(key.clone()).sign(body).to_bytes());
        assert!(verify_signature(body, Some(&sig), &pem));
        assert!(!verify_signature(b"{}", Some(&sig), &pem));
        assert!(!verify_signature(body, None, &pem));
        assert!(!verify_signature(body, Some("not*base64"), &pem));
        assert!(!verify_signature(body, Some(&sig), WISE_WEBHOOK_KEY_PRODUCTION));
        assert_eq!(crate::wise_api::sign_ott("ott", &key).len(), sig.len());
    }
}
