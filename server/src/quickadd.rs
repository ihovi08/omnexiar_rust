//! Quick-add syntax for tasks (src/lib/quickadd.ts): "Fix login @tom !high ^fri #backend".
//! @name → assignee (first name, or a prefix of the full name without spaces), !low|!medium|!high|!urgent (or !1–!4)
//! → priority, ^today|^tomorrow|^mon…^sun|^+3d|^+2w|^2026-12-01 → due date (noon, server local time), #label → labels.
use chrono::{Datelike, Duration, Local, NaiveDate, NaiveDateTime, TimeZone};

pub struct QuickAdd {
    pub title: String,
    pub assignee: Option<(String, String)>,
    pub priority: Option<&'static str>,
    pub due: Option<NaiveDateTime>,
    pub labels: Vec<String>,
}

fn prio(t: &str) -> Option<&'static str> {
    Some(match t {
        "low" | "l" | "1" => "LOW",
        "med" | "medium" | "m" | "2" => "MEDIUM",
        "high" | "h" | "3" => "HIGH",
        "urgent" | "u" | "4" => "URGENT",
        _ => return None,
    })
}

fn noon(d: NaiveDate) -> Option<NaiveDateTime> {
    Local.from_local_datetime(&d.and_hms_opt(12, 0, 0)?).earliest().map(|t| t.naive_utc())
}

pub fn parse_due(token: &str) -> Option<NaiveDateTime> {
    let t = token.to_lowercase();
    let today = Local::now().date_naive();
    if t == "today" {
        return noon(today);
    }
    if t == "tomorrow" || t == "tmr" {
        return noon(today + Duration::days(1));
    }
    if let Some(rest) = t.strip_prefix('+') {
        let (n, unit) = rest.split_at(rest.len().saturating_sub(1));
        if (1..=3).contains(&n.len()) && n.chars().all(|c| c.is_ascii_digit()) && (unit == "d" || unit == "w") {
            let n: i64 = n.parse().ok()?;
            return noon(today + Duration::days(n * if unit == "w" { 7 } else { 1 }));
        }
    }
    const DAYS: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];
    if t.len() >= 3 {
        if let Some(dow) = DAYS.iter().position(|d| t.starts_with(d)) {
            let cur = today.weekday().num_days_from_sunday() as i64;
            let diff = match (dow as i64 - cur + 7) % 7 { 0 => 7, d => d };
            return noon(today + Duration::days(diff));
        }
    }
    if t.len() == 10 && t.as_bytes()[4] == b'-' && t.as_bytes()[7] == b'-' {
        return noon(NaiveDate::parse_from_str(&t, "%Y-%m-%d").ok()?);
    }
    None
}

pub fn parse(raw: &str, users: &[(String, String)]) -> QuickAdd {
    let mut out = QuickAdd { title: String::new(), assignee: None, priority: None, due: None, labels: vec![] };
    let mut rest = vec![];
    for tok in raw.split_whitespace() {
        let mut chars = tok.chars();
        let first = chars.next().unwrap_or(' ');
        let tail: String = chars.collect();
        if tok.chars().count() > 1 {
            match first {
                '@' => {
                    let q = tail.to_lowercase();
                    let u = users
                        .iter()
                        .find(|(_, n)| n.to_lowercase().split(' ').next() == Some(q.as_str()))
                        .or_else(|| users.iter().find(|(_, n)| n.to_lowercase().split_whitespace().collect::<String>().starts_with(&q)));
                    if let Some(u) = u {
                        out.assignee = Some(u.clone());
                        continue;
                    }
                }
                '!' => {
                    if let Some(p) = prio(&tail.to_lowercase()) {
                        out.priority = Some(p);
                        continue;
                    }
                }
                '^' => {
                    if let Some(d) = parse_due(&tail) {
                        out.due = Some(d);
                        continue;
                    }
                }
                '#' => {
                    out.labels.push(tail.to_lowercase());
                    continue;
                }
                _ => {}
            }
        }
        rest.push(tok);
    }
    out.title = rest.join(" ").trim().to_string();
    out
}
