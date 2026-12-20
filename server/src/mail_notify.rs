//! The email side of notify() (src/lib/notify.ts with lib/notify-prefs.ts): each recipient's Settings →
//! Notifications switches decide. Email goes out when the row's email switch is on (or its default), the master email
//! switch is on, and the person isn't paused, in quiet hours (18:00–08:00 company time) or on a muted weekend —
//! except signature requests and direct messages, which always get through. Signing emails are sent by the contract
//! flow itself, so those rows never send a second copy here. Types outside the catalogue never email.
use crate::mail::{self, Email, Opts};
use chrono::{Datelike, NaiveDateTime, Timelike, Utc};

/// (row key, notification types, email default, email locked)
const PREFS: [(&str, &[&str], bool, bool); 13] = [
    ("ASSIGNED", &["ASSIGNED"], true, false),
    ("MENTION", &["MENTION"], false, false),
    ("COMMENT", &["COMMENT"], false, false),
    ("DUE", &["DUE", "OVERDUE"], true, false),
    ("TIMESHEET_DUE", &["TIMESHEET_DUE"], true, false),
    ("TIMER_LONG", &["TIMER_LONG"], false, false),
    ("TIMESHEET_RESULT", &["TIMESHEET_APPROVED", "TIMESHEET_REJECTED"], true, false),
    ("TIMESHEET_SUBMITTED", &["TIMESHEET_SUBMITTED"], false, false),
    ("LEAVE_REQUEST", &["LEAVE_REQUEST", "LEAVE_SUBMITTED", "TIME_OFF_REQUEST"], true, false),
    ("SIGN_REQUEST", &["SIGN_REQUEST"], true, true),
    ("SIGN_RESULT", &["SIGNED", "DECLINED", "COMPLETED"], true, true),
    ("DM", &["DM"], false, false),
    ("CHANNEL_MENTION", &["CHANNEL_MENTION"], false, false),
];
const QUIET_FROM: u32 = 18;
const QUIET_TO: u32 = 8;

/// prefKeyFor(): (key, email default, email locked).
fn pref_for(kind: &str, href: &str) -> Option<(&'static str, bool, bool)> {
    let kind = if kind == "MENTION" && href.starts_with("/chat") { "CHANNEL_MENTION" } else { kind };
    PREFS.iter().find(|p| p.1.contains(&kind)).map(|p| (p.0, p.2, p.3))
}

/// Hour and weekday (0 = Sunday) now in the company timezone.
pub async fn company_clock(db: &sqlx::PgPool) -> (u32, u32) {
    let tz: Option<String> = sqlx::query_scalar(r#"select timezone from "Company" where id = 'company'"#).fetch_optional(db).await.ok().flatten();
    let tz: chrono_tz::Tz = tz.as_deref().and_then(|t| t.parse().ok()).unwrap_or(chrono_tz::Europe::London);
    let now = Utc::now().with_timezone(&tz);
    (now.hour(), now.weekday().num_days_from_sunday())
}

/// Called by shared::notify after the inbox rows are written. Runs in the background; never fails the action.
pub fn emails(db: &sqlx::PgPool, ids: Vec<String>, kind: &str, title: &str, body: Option<&str>, href: &str) {
    let Some((key, default_email, locked)) = pref_for(kind, href) else { return };
    if locked || ids.is_empty() { return; }
    let (db, title, body, href) = (db.clone(), title.to_string(), body.map(|b| b.chars().take(200).collect::<String>()), href.to_string());
    tokio::spawn(async move {
        let urgent = key == "SIGN_REQUEST" || key == "DM";
        let (hour, weekday) = company_clock(&db).await;
        let in_quiet = hour >= QUIET_FROM || hour < QUIET_TO;
        let weekend = weekday == 0 || weekday == 6;
        type Row = (String, String, Option<bool>, Option<bool>, Option<NaiveDateTime>, Option<bool>, Option<bool>);
        let rows: Vec<Row> = match sqlx::query_as(
            r#"select u.email, u.name, p.email, s."emailOn", s."pausedUntil", s."quietHours", s."muteWeekends"
               from "User" u left join "NotificationPref" p on p."userId" = u.id and p.type = $2
               left join "NotificationSettings" s on s."userId" = u.id
               where u.id = any($1) and u.active"#,
        ).bind(&ids).bind(key).fetch_all(&db).await {
            Ok(r) => r,
            Err(e) => { eprintln!("[notify] email lookup failed: {e}"); return; }
        };
        let now = crate::util::now();
        let link = if href.starts_with('/') { format!("{}{href}", crate::util::app_url()) } else { crate::util::app_url() };
        for (to, name, pref, email_on, paused, quiet, mute) in rows {
            let held = !urgent && (paused.is_some_and(|p| p > now) || (quiet == Some(true) && in_quiet) || (mute == Some(true) && weekend));
            if !pref.unwrap_or(default_email) || !email_on.unwrap_or(true) || held { continue; }
            let first = name.split_whitespace().next().unwrap_or("").to_string();
            let mut e = Email::new(title.clone()).greeting(format!("Hi {first},")).button("Open in {{brand}}", link.clone())
                .note("You can change which emails you get in Settings → Notifications.");
            if let Some(b) = &body { e = e.p(b.clone()); }
            // Branded per recipient: team → Omnexiar, a client's people → their client's trading name.
            if let Err(err) = mail::send(&db, &to, &title, e, Opts::default()).await { eprintln!("[notify] email failed: {err}"); }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pref_rows() {
        assert_eq!(pref_for("ASSIGNED", "/boards/x"), Some(("ASSIGNED", true, false)));
        assert_eq!(pref_for("MENTION", "/chat/c1"), Some(("CHANNEL_MENTION", false, false)));
        assert_eq!(pref_for("SIGNED", "/contracts/1"), Some(("SIGN_RESULT", true, true)));
        assert_eq!(pref_for("SUBK_INVOICE_APPROVED", "/my-invoices"), None);
    }
}
