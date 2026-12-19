//! Time off rules and the England & Wales bank-holiday calendar (src/lib/leave.ts, onLeave and
//! leaveSecondsByUser in src/lib/timeoff.ts). Dates are local calendar days; the TimeOff table stores
//! each one as its local midnight.
use crate::shared::{local_date, local_midnight};
use crate::{ApiError, Shared};
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime};
use std::collections::HashMap;

pub const LEAVE_DAY_SEC: i64 = 8 * 3600;

pub fn leave_label(kind: &str) -> &'static str {
    match kind {
        "SICK" => "Sick",
        "UNPAID" => "Unpaid leave",
        _ => "Annual leave",
    }
}

/// gov.uk bank holidays for England and Wales (substitute days included).
pub const BANK_HOLIDAYS: [(&str, &str); 32] = [
    ("2025-01-01", "New Year’s Day"), ("2025-04-18", "Good Friday"), ("2025-04-21", "Easter Monday"), ("2025-05-05", "Early May bank holiday"),
    ("2025-05-26", "Spring bank holiday"), ("2025-08-25", "Summer bank holiday"), ("2025-12-25", "Christmas Day"), ("2025-12-26", "Boxing Day"),
    ("2026-01-01", "New Year’s Day"), ("2026-04-03", "Good Friday"), ("2026-04-06", "Easter Monday"), ("2026-05-04", "Early May bank holiday"),
    ("2026-05-25", "Spring bank holiday"), ("2026-08-31", "Summer bank holiday"), ("2026-12-25", "Christmas Day"), ("2026-12-28", "Boxing Day (substitute day)"),
    ("2027-01-01", "New Year’s Day"), ("2027-03-26", "Good Friday"), ("2027-03-29", "Easter Monday"), ("2027-05-03", "Early May bank holiday"),
    ("2027-05-31", "Spring bank holiday"), ("2027-08-30", "Summer bank holiday"), ("2027-12-27", "Christmas Day (substitute day)"), ("2027-12-28", "Boxing Day (substitute day)"),
    ("2028-01-03", "New Year’s Day (substitute day)"), ("2028-04-14", "Good Friday"), ("2028-04-17", "Easter Monday"), ("2028-05-01", "Early May bank holiday"),
    ("2028-05-29", "Spring bank holiday"), ("2028-08-28", "Summer bank holiday"), ("2028-12-25", "Christmas Day"), ("2028-12-26", "Boxing Day"),
];

pub fn bank_holiday(d: NaiveDate) -> Option<&'static str> {
    let k = d.format("%Y-%m-%d").to_string();
    BANK_HOLIDAYS.iter().find(|h| h.0 == k).map(|h| h.1)
}
pub fn is_weekend(d: NaiveDate) -> bool { d.weekday().num_days_from_monday() >= 5 }
pub fn is_working_day(d: NaiveDate) -> bool { !is_weekend(d) && bank_holiday(d).is_none() }

#[derive(Clone, sqlx::FromRow)]
#[allow(dead_code)] // id and status are read by the Time off tab
pub struct LeaveRow {
    pub id: String,
    #[sqlx(rename = "userId")]
    pub user_id: String,
    #[sqlx(rename = "type")]
    pub kind: String,
    #[sqlx(rename = "startDate")]
    pub start_date: NaiveDateTime,
    #[sqlx(rename = "endDate")]
    pub end_date: NaiveDateTime,
    #[sqlx(rename = "startHalf")]
    pub start_half: bool,
    #[sqlx(rename = "endHalf")]
    pub end_half: bool,
    pub status: String,
}
impl LeaveRow {
    pub fn start(&self) -> NaiveDate { local_date(self.start_date) }
    pub fn end(&self) -> NaiveDate { local_date(self.end_date) }
    /// Fraction of a working day (0, 0.5 or 1) the span takes on `d`.
    pub fn fraction(&self, d: NaiveDate) -> f64 {
        let (s, e) = (self.start(), self.end());
        if d < s || d > e || !is_working_day(d) { return 0.0; }
        if s == e { return if self.start_half || self.end_half { 0.5 } else { 1.0 }; }
        if (d == s && self.start_half) || (d == e && self.end_half) { return 0.5; }
        1.0
    }
    /// Working days the span takes inside [from, to] (inclusive).
    pub fn days_between(&self, from: NaiveDate, to: NaiveDate) -> f64 {
        let (mut d, end) = (from.max(self.start()), to.min(self.end()));
        let mut n = 0.0;
        while d <= end {
            n += self.fraction(d);
            d += Duration::days(1);
        }
        n
    }
}

pub const LEAVE_SELECT: &str = r#"select id, "userId", type, "startDate", "endDate", "startHalf", "endHalf", status from "TimeOff""#;

/// Approved leave overlapping [from, to] (inclusive local dates).
pub async fn approved_between(state: &Shared, ids: &[String], from: NaiveDate, to: NaiveDate) -> Result<Vec<LeaveRow>, ApiError> {
    Ok(sqlx::query_as::<_, LeaveRow>(&format!(r#"{LEAVE_SELECT} where "userId" = any($1) and status = 'APPROVED' and "startDate" <= $2 and "endDate" >= $3"#))
        .bind(ids).bind(local_midnight(to)).bind(local_midnight(from)).fetch_all(&state.db).await?)
}

/// leaveSecondsByUser: approved leave in [from, to) as seconds (8 h a working day).
pub async fn leave_seconds_by_user(state: &Shared, ids: &[String], from: NaiveDate, to: NaiveDate) -> Result<HashMap<String, i64>, ApiError> {
    let last = to - Duration::days(1);
    let mut out = HashMap::new();
    for r in approved_between(state, ids, from, last).await? {
        *out.entry(r.user_id.clone()).or_insert(0) += (r.days_between(from, last) * LEAVE_DAY_SEC as f64) as i64;
    }
    Ok(out)
}

#[allow(dead_code)] // label is read by the Time off tab
pub struct Away {
    pub kind: String,
    pub label: &'static str,
    pub back_on: NaiveDate,
}

/// onLeave: who is on approved leave on `day`, and the first working day they are back.
pub async fn on_leave(state: &Shared, ids: &[String], day: NaiveDate) -> Result<HashMap<String, Away>, ApiError> {
    let mut out = HashMap::new();
    for r in approved_between(state, ids, day, day).await? {
        if r.fraction(day) == 0.0 && is_working_day(day) { continue; }
        let mut back = r.end() + Duration::days(1);
        while !is_working_day(back) { back += Duration::days(1); }
        out.insert(r.user_id.clone(), Away { kind: r.kind.clone(), label: leave_label(&r.kind), back_on: back });
    }
    Ok(out)
}
