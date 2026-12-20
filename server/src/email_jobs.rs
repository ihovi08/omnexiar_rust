//! Background jobs that send email, started once at boot like the Next custom server (server.ts):
//! - invoice reminders (lib/invoice-reminders.ts startInvoiceReminders): first run after 60 s, then hourly;
//!   off with INVOICE_REMINDERS=off;
//! - automatic draft invoices (lib/invoice-auto.ts via scheduleJob "auto-invoices"): after 90 s, then hourly; off with
//!   INVOICE_AUTO=off. These never email the client: owners and Finance get an in-app note (and its email, per prefs);
//! - time tracking reminders (lib/time-reminders.ts startTimeReminders): first run after 90 s, then every 15 minutes;
//!   off with TIME_REMINDERS=off.
use crate::mail::{self, Email, Opts};
use crate::shared::{local_midnight, period_start};
use crate::util;
use chrono::{Datelike, Duration, Local, NaiveDate, NaiveDateTime, Timelike, Utc};
use serde::{Deserialize, Serialize};

fn off(var: &str) -> bool { std::env::var(var).map(|v| v == "off").unwrap_or(false) }

pub fn start(db: sqlx::PgPool) {
    if !off("INVOICE_REMINDERS") {
        let db = db.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(60)).await;
            let mut every = tokio::time::interval(std::time::Duration::from_secs(3600));
            loop {
                every.tick().await;
                let n = crate::email_invoices::run_reminders(&db).await;
                if n > 0 { println!("[reminders] sent {n} invoice reminder{}", if n == 1 { "" } else { "s" }); }
            }
        });
    }
    // scheduleJob("auto-invoices", "INVOICE_AUTO"): draft invoices from billing rates, after 90 s and then hourly.
    if !off("INVOICE_AUTO") {
        let db = db.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(90)).await;
            let mut every = tokio::time::interval(std::time::Duration::from_secs(3600));
            loop {
                every.tick().await;
                match crate::email_auto_invoices::run(&db, crate::finance::today()).await {
                    Ok(c) if !c.is_empty() => println!("[auto-invoices] created {}", c.join(", ")),
                    Ok(_) => {}
                    Err(e) => eprintln!("[auto-invoices] run failed: {}", e.1),
                }
            }
        });
    }
    if !off("TIME_REMINDERS") {
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(90)).await;
            let mut every = tokio::time::interval(std::time::Duration::from_secs(15 * 60));
            loop {
                every.tick().await;
                match run_time_reminders(&db, Utc::now()).await {
                    Ok(n) if n > 0 => println!("[time-reminders] sent {n}"),
                    Ok(_) => {}
                    Err(e) => eprintln!("[time-reminders] run failed: {e}"),
                }
            }
        });
    }
}

// ───────────── Time tracking reminders ─────────────

/// The reminder part of Settings → Time tracking (TimeRulesSchema defaults).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Rules { weekly_goal_h: f64, remind: bool, remind_at: String, remind_in_app: bool, remind_email: bool, tell_managers: bool }
impl Default for Rules {
    fn default() -> Self { Rules { weekly_goal_h: 40.0, remind: true, remind_at: "16:00".into(), remind_in_app: true, remind_email: false, tell_managers: true } }
}

/// Dedup state (WorkspaceSetting "timeRemindersState"), so a restart or two overlapping runs don't send twice.
#[derive(Deserialize, Serialize, Default, Clone)]
#[serde(rename_all = "camelCase")]
struct ReminderState {
    #[serde(skip_serializing_if = "Option::is_none")] reminded_on: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")] managers_for: Option<String>,
}

async fn setting(db: &sqlx::PgPool, key: &str) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(r#"select value from "WorkspaceSetting" where key = $1"#).bind(key).fetch_optional(db).await
}
async fn write_state(db: &sqlx::PgPool, s: &ReminderState) -> Result<(), sqlx::Error> {
    sqlx::query(r#"insert into "WorkspaceSetting" (key, value, "updatedAt") values ('timeRemindersState', $1, $2)
        on conflict (key) do update set value = excluded.value, "updatedAt" = excluded."updatedAt""#)
        .bind(serde_json::to_string(s).unwrap_or_else(|_| "{}".into())).bind(util::now()).execute(db).await?;
    Ok(())
}

/// formatHM(): "2:05".
pub fn format_hm(sec: i64) -> String {
    let m = ((sec.abs() as f64) / 60.0).round() as i64;
    format!("{}{}:{:02}", if sec < 0 { "-" } else { "" }, m / 60, m % 60)
}

struct Person { id: String, email: String, name: String }
struct Note { title: String, body: String, href: String }

/// deliver(): one reminder over the channels the workspace picked; the person's own "Timesheet due" email switch and
/// master email switch still apply. (Browser and iPhone push aren't in the Rust build.)
async fn deliver(db: &sqlx::PgPool, u: &Person, in_app: bool, email: bool, n: &Note) -> Result<(), sqlx::Error> {
    if in_app {
        sqlx::query(r#"insert into "Notification" (id, "userId", type, title, body, href, "actorName", read, "createdAt") values ($1, $2, 'TIMESHEET_DUE', $3, $4, $5, null, false, $6)"#)
            .bind(util::new_id()).bind(&u.id).bind(&n.title).bind(&n.body).bind(&n.href).bind(util::now()).execute(db).await?;
    }
    if email {
        let pref: Option<bool> = sqlx::query_scalar(r#"select email from "NotificationPref" where "userId" = $1 and type = 'TIMESHEET_DUE'"#).bind(&u.id).fetch_optional(db).await?;
        let on: Option<bool> = sqlx::query_scalar(r#"select "emailOn" from "NotificationSettings" where "userId" = $1"#).bind(&u.id).fetch_optional(db).await?;
        if pref != Some(false) && on != Some(false) {
            let e = Email::new(n.title.clone()).greeting(format!("Hi {},", u.name.split_whitespace().next().unwrap_or(""))).p(n.body.clone())
                .button("Open in {{brand}}", format!("{}{}", util::app_url(), n.href)).note("Your workspace sends this from Settings → Time tracking.");
            if let Err(err) = mail::send(db, &u.email, &n.title, e, Opts::default()).await { eprintln!("[time-reminders] email failed: {err}"); }
        }
    }
    Ok(())
}

/// runTimeReminders(): (1) on workdays at or after the chosen time, once a day, everyone below their daily goal;
/// (2) two days before the pay period's last day, each manager (owners for people without one) hears who hasn't
/// submitted their timesheet yet. Returns how many reminders went out.
pub async fn run_time_reminders(db: &sqlx::PgPool, now: chrono::DateTime<Utc>) -> Result<usize, sqlx::Error> {
    let rules: Rules = setting(db, "timeRules").await?.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
    if !rules.remind && !rules.tell_managers { return Ok(0); }
    let tz: Option<String> = sqlx::query_scalar(r#"select timezone from "Company" where id = 'company'"#).fetch_optional(db).await?;
    let tz: chrono_tz::Tz = tz.as_deref().and_then(|t| t.parse().ok()).unwrap_or(chrono_tz::Europe::London);
    let z = now.with_timezone(&tz);
    let (zdate, ztime, weekday) = (z.format("%Y-%m-%d").to_string(), format!("{:02}:{:02}", z.hour(), z.minute()), z.weekday().num_days_from_sunday());
    let mut state: ReminderState = setting(db, "timeRemindersState").await?.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
    let now_utc = now.naive_utc();
    let local_today = now.with_timezone(&Local).date_naive();
    let mut sent = 0;

    // 1) Daily goal reminder.
    if rules.remind && (1..=5).contains(&weekday) && ztime >= rules.remind_at && state.reminded_on.as_deref() != Some(&zdate) {
        state.reminded_on = Some(zdate.clone());
        write_state(db, &state).await?; // claim first: never twice the same day
        let goal = ((rules.weekly_goal_h / 5.0) * 3600.0) as i64;
        let users: Vec<(String, String, String)> = sqlx::query_as(r#"select id, email, name from "User" where active and role <> 'CLIENT'"#).fetch_all(db).await?;
        let (from, to) = (local_midnight(local_today), local_midnight(local_today + Duration::days(1)));
        let entries: Vec<(String, NaiveDateTime, Option<NaiveDateTime>, i32)> = sqlx::query_as(
            r#"select "userId", "startedAt", "endedAt", "durationSec" from "TimeEntry" where "startedAt" >= $1 and "startedAt" < $2"#,
        ).bind(from).bind(to).fetch_all(db).await?;
        for (id, email, name) in users {
            let sec: i64 = entries.iter().filter(|e| e.0 == id).map(|e| if e.2.is_some() { e.3 as i64 } else { (now_utc - e.1).num_seconds().max(0) }).sum();
            if sec >= goal { continue; }
            let n = Note { title: format!("{} to go for today’s {}", format_hm(goal - sec), format_hm(goal)), body: format!("Sent at {} · plan the rest of the day or add time you already worked.", rules.remind_at), href: "/timesheet?tab=track".into() };
            deliver(db, &Person { id, email, name }, rules.remind_in_app, rules.remind_email, &n).await?;
            sent += 1;
        }
    }

    // 2) Managers: two days before the pay period's last day.
    let p_start = period_start(local_today);
    let p_last = p_start + Duration::days(13);
    let (pstart, plast) = (iso(p_start), iso(p_last));
    if rules.tell_managers && zdate == iso(p_start + Duration::days(11)) && state.managers_for.as_deref() != Some(&pstart) {
        state.managers_for = Some(pstart.clone());
        write_state(db, &state).await?;
        let people: Vec<(String, String, Option<String>)> = sqlx::query_as(r#"select id, name, "managerId" from "User" where active and role not in ('CLIENT', 'ADMIN') order by name"#).fetch_all(db).await?;
        let weeks = vec![local_midnight(p_start), local_midnight(p_start + Duration::days(7))];
        let done: Vec<String> = sqlx::query_scalar(r#"select "userId" from "Timesheet" where "weekStart" = any($1) and status in ('SUBMITTED', 'APPROVED')"#).bind(&weeks).fetch_all(db).await?;
        let admins: Vec<String> = sqlx::query_scalar(r#"select id from "User" where active and role = 'ADMIN'"#).fetch_all(db).await?;
        let mut by_manager: Vec<(String, Vec<String>)> = vec![];
        for (id, name, manager) in people.into_iter().filter(|p| !done.contains(&p.0)) {
            let _ = id;
            let to = match manager { Some(m) => vec![m], None => admins.clone() };
            for m in to {
                match by_manager.iter_mut().find(|x| x.0 == m) { Some(x) => x.1.push(name.clone()), None => by_manager.push((m, vec![name.clone()])) }
            }
        }
        for (mid, names) in by_manager {
            let Some((email, name)) = sqlx::query_as::<_, (String, String)>(r#"select email, name from "User" where id = $1 and active"#).bind(&mid).fetch_optional(db).await? else { continue };
            let more = if names.len() > 4 { format!(" +{} more", names.len() - 4) } else { String::new() };
            let n = Note {
                title: format!("{} timesheet{} not submitted yet", names.len(), if names.len() == 1 { "" } else { "s" }),
                body: format!("{}{more} · pay period ends {plast}.", names.iter().take(4).cloned().collect::<Vec<_>>().join(", ")),
                href: format!("/timesheet?tab=approvals&period={pstart}"),
            };
            deliver(db, &Person { id: mid, email, name }, true, rules.remind_email, &n).await?;
            sent += 1;
        }
    }
    Ok(sent)
}

fn iso(d: NaiveDate) -> String { d.format("%Y-%m-%d").to_string() }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hm() { assert_eq!(format_hm(5 * 3600 + 300), "5:05"); assert_eq!(format_hm(28_800), "8:00"); assert_eq!(format_hm(-90), "-0:02"); }
    #[test]
    fn rules_defaults() {
        let r: Rules = serde_json::from_str(r#"{"remindEmail":true,"weeklyGoalH":37.5}"#).unwrap();
        assert!(r.remind && r.remind_email && r.tell_managers && r.remind_at == "16:00" && r.weekly_goal_h == 37.5);
    }
}
