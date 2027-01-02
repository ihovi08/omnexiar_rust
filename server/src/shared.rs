//! Helpers shared by several areas: the task history (src/lib/activity.ts), in-app notifications
//! (src/lib/notify.ts), the time tracking rules (src/lib/time-rules.ts) and pay periods (src/lib/periods.ts).
use crate::{util, ApiError};
use chrono::{Datelike, Duration, Local, NaiveDate, NaiveDateTime, TimeZone};
use serde::Deserialize;
use serde_json::Value;
use sqlx::PgExecutor;

/// Append-only task history: this only ever inserts.
pub async fn log_activity<'e>(
    db: impl PgExecutor<'e>,
    task_id: &str,
    board_id: &str,
    actor: Option<&str>,
    kind: &str,
    data: Option<Value>,
) -> Result<(), ApiError> {
    let data: Option<String> = data.map(|d| d.to_string().chars().take(2000).collect());
    sqlx::query(r#"insert into "TaskActivity" (id, "taskId", "boardId", "actorId", type, data, "createdAt") values ($1, $2, $3, $4, $5, $6, $7)"#)
        .bind(util::new_id())
        .bind(task_id)
        .bind(board_id)
        .bind(actor)
        .bind(kind)
        .bind(data)
        .bind(util::now())
        .execute(db)
        .await?;
    Ok(())
}

// ---------- notifications ----------

pub struct Notify<'a> {
    pub kind: &'a str,
    pub title: String,
    pub body: Option<String>,
    pub href: String,
    pub actor_name: Option<String>,
}

/// The preference row that controls a notification type, and its defaults (in-app, email).
fn pref_for(kind: &str, href: &str) -> Option<(&'static str, bool)> {
    if kind == "MENTION" && href.starts_with("/chat") {
        return Some(("CHANNEL_MENTION", true));
    }
    let table: [(&str, &[&str]); 13] = [
        ("ASSIGNED", &["ASSIGNED"]),
        ("MENTION", &["MENTION"]),
        ("COMMENT", &["COMMENT"]),
        ("DUE", &["DUE", "OVERDUE"]),
        ("TIMESHEET_DUE", &["TIMESHEET_DUE"]),
        ("TIMER_LONG", &["TIMER_LONG"]),
        ("TIMESHEET_RESULT", &["TIMESHEET_APPROVED", "TIMESHEET_REJECTED"]),
        ("TIMESHEET_SUBMITTED", &["TIMESHEET_SUBMITTED"]),
        ("LEAVE_REQUEST", &["LEAVE_REQUEST", "LEAVE_SUBMITTED", "TIME_OFF_REQUEST"]),
        ("SIGN_REQUEST", &["SIGN_REQUEST"]),
        ("SIGN_RESULT", &["SIGNED", "DECLINED", "COMPLETED"]),
        ("DM", &["DM"]),
        ("CHANNEL_MENTION", &["CHANNEL_MENTION"]),
    ];
    // Every row defaults to in-app on.
    table.iter().find(|(_, types)| types.contains(&kind)).map(|(k, _)| (*k, true))
}

/// Inbox notifications, honouring each person's in-app switch (Settings → Notifications).
/// Email goes out per each person's email switches (mail_notify.rs) and live pop-ups through live_hub.rs.
/// Not ported yet: browser/iPhone push and Slack relay (they are skipped, not faked).
pub async fn notify(db: &sqlx::PgPool, ids: &[Option<String>], n: Notify<'_>, except: Option<&str>) -> Result<Vec<String>, ApiError> {
    let mut want: Vec<String> = ids.iter().flatten().filter(|id| Some(id.as_str()) != except).cloned().collect();
    want.sort();
    want.dedup();
    if want.is_empty() {
        return Ok(vec![]);
    }
    let active: Vec<(String,)> = sqlx::query_as(r#"select id from "User" where id = any($1) and active"#).bind(&want).fetch_all(db).await?;
    let pref = pref_for(n.kind, &n.href);
    let mut to = vec![];
    for (uid,) in active {
        let in_app = match pref {
            Some((key, default)) => {
                let row: Option<(bool,)> = sqlx::query_as(r#"select "inApp" from "NotificationPref" where "userId" = $1 and type = $2"#)
                    .bind(&uid)
                    .bind(key)
                    .fetch_optional(db)
                    .await?;
                row.map(|r| r.0).unwrap_or(default)
            }
            None => true,
        };
        if in_app {
            to.push(uid);
        }
    }
    let body: Option<String> = n.body.map(|b| b.chars().take(200).collect());
    // Email per each person's Settings → Notifications (mail_notify.rs), in the background.
    crate::mail_notify::emails(db, want.clone(), n.kind, &n.title, body.as_deref(), &n.href);
    for uid in &to {
        sqlx::query(r#"insert into "Notification" (id, "userId", type, title, body, href, "actorName", read, "createdAt") values ($1, $2, $3, $4, $5, $6, $7, false, $8)"#)
            .bind(util::new_id())
            .bind(uid)
            .bind(n.kind)
            .bind(&n.title)
            .bind(&body)
            .bind(&n.href)
            .bind(&n.actor_name)
            .bind(util::now())
            .execute(db)
            .await?;
    }
    // Live pop-up and bell in each recipient's open tabs (the emitTo in notify.ts).
    crate::live_hub::notified(db, &to, n.kind, &n.title, body.as_deref(), &n.href, n.actor_name.as_deref()).await;
    Ok(to)
}

/// People whose full name is @mentioned in the text.
pub async fn mentioned_user_ids(db: &sqlx::PgPool, text: &str) -> Result<Vec<String>, ApiError> {
    if !text.contains('@') {
        return Ok(vec![]);
    }
    let users: Vec<(String, String)> = sqlx::query_as(r#"select id, name from "User""#).fetch_all(db).await?;
    Ok(users.into_iter().filter(|(_, n)| text.contains(&format!("@{n}"))).map(|(id, _)| id).collect())
}

// ---------- time tracking rules (WorkspaceSetting "timeRules") ----------

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct TimeRules {
    pub require_note: bool,
    pub billable_default: bool,
    pub flag_after_h: i64,
    pub weekly_goal_h: f64,
    pub lock_older: bool,
    pub lock_older_days: i64,
    pub require_tags: bool,
    pub split_at_midnight: bool,
    pub round_mode: String,
    pub round_min: i64,
    pub billable_goal_pct: i64,
    pub deep_work: bool,
    pub deep_block_min: i64,
    pub deep_break_min: i64,
    pub deep_long_break_min: i64,
}
impl Default for TimeRules {
    fn default() -> Self {
        Self {
            require_note: false,
            billable_default: true,
            flag_after_h: 10,
            weekly_goal_h: 40.0,
            lock_older: false,
            lock_older_days: 14,
            require_tags: false,
            split_at_midnight: true,
            round_mode: "off".into(),
            round_min: 5,
            billable_goal_pct: 80,
            deep_work: true,
            deep_block_min: 25,
            deep_break_min: 5,
            deep_long_break_min: 15,
        }
    }
}

pub async fn time_rules(db: &sqlx::PgPool) -> TimeRules {
    let row: Option<(String,)> = sqlx::query_as(r#"select value from "WorkspaceSetting" where key = 'timeRules'"#)
        .fetch_optional(db)
        .await
        .ok()
        .flatten();
    row.and_then(|(v,)| serde_json::from_str(&v).ok()).unwrap_or_default()
}

pub fn round_seconds(sec: i64, r: &TimeRules) -> i64 {
    if r.round_mode == "off" || sec <= 0 {
        return sec;
    }
    let step = (r.round_min * 60) as f64;
    let x = sec as f64 / step;
    let n = match r.round_mode.as_str() {
        "up" => x.ceil(),
        "down" => x.floor(),
        _ => x.round(),
    };
    ((n * step) as i64).max(step as i64)
}

// ---------- dates in server local time (like the Node server), stored as UTC ----------

pub fn local_midnight(d: NaiveDate) -> NaiveDateTime {
    Local.from_local_datetime(&d.and_hms_opt(0, 0, 0).unwrap()).earliest().map(|t| t.naive_utc()).unwrap_or(d.and_hms_opt(0, 0, 0).unwrap())
}
pub fn local_date(utc: NaiveDateTime) -> NaiveDate { Local.from_utc_datetime(&utc).date_naive() }
pub fn week_start(d: NaiveDate) -> NaiveDate { d - Duration::days(d.weekday().num_days_from_monday() as i64) }

/// Two-week pay periods anchored on Monday 5 Jan 2026.
pub fn period_start(d: NaiveDate) -> NaiveDate {
    let anchor = NaiveDate::from_ymd_opt(2026, 1, 5).unwrap();
    let idx = (d - anchor).num_days().div_euclid(14);
    anchor + Duration::days(idx * 14)
}

/// Entries in a closed pay period, past the lock window, or in a submitted/approved week can't change.
pub async fn assert_week_editable(db: &sqlx::PgPool, user_id: &str, at: NaiveDateTime, role: Option<&str>) -> Result<(), ApiError> {
    let day = local_date(at);
    let closed: Option<(Option<NaiveDateTime>,)> = sqlx::query_as(r#"select "closedAt" from "PayPeriod" where start = $1"#)
        .bind(local_midnight(period_start(day)))
        .fetch_optional(db)
        .await?;
    if closed.and_then(|c| c.0).is_some() {
        return Err(ApiError::bad("This pay period is closed for payroll"));
    }
    if let Some(role) = role.filter(|r| *r != "ADMIN") {
        let _ = role;
        let r = time_rules(db).await;
        if r.lock_older && at < util::now() - Duration::days(r.lock_older_days) {
            return Err(ApiError::bad(format!("Entries older than {} days are locked. Ask an owner to change them.", r.lock_older_days)));
        }
    }
    let sheet: Option<(String,)> = sqlx::query_as(r#"select status from "Timesheet" where "userId" = $1 and "weekStart" = $2"#)
        .bind(user_id)
        .bind(local_midnight(week_start(day)))
        .fetch_optional(db)
        .await?;
    if matches!(sheet.as_ref().map(|s| s.0.as_str()), Some("SUBMITTED") | Some("APPROVED")) {
        return Err(ApiError::bad("This week's timesheet is locked. Reopen it on your timesheet (owners) or ask your manager."));
    }
    Ok(())
}

/// Stop the person's running timer (if any). With "split at midnight", one entry per day.
/// Stops my running timer. Returns false when it ran under a minute: that entry is discarded, not saved as 0:00.
pub async fn stop_running(db: &sqlx::PgPool, user_id: &str, at: Option<NaiveDateTime>) -> Result<bool, ApiError> {
    type Running = (String, NaiveDateTime, Option<String>, Option<String>, bool, String);
    let run: Option<Running> = sqlx::query_as(
        r#"select id, "startedAt", "taskId", note, billable, source from "TimeEntry" where "userId" = $1 and "endedAt" is null limit 1"#,
    )
    .bind(user_id)
    .fetch_optional(db)
    .await?;
    let Some((id, started, task, note, billable, source)) = run else { return Ok(true) };
    let now = util::now();
    let ended = at.filter(|a| *a > started && *a <= now).unwrap_or(now);
    if (ended - started).num_seconds() < 60 {
        sqlx::query(r#"delete from "TimeEntry" where id = $1"#).bind(&id).execute(db).await?;
        return Ok(false);
    }
    let midnight = local_midnight(local_date(started) + Duration::days(1));
    if ended > midnight && time_rules(db).await.split_at_midnight {
        sqlx::query(r#"update "TimeEntry" set "endedAt" = $2, "durationSec" = $3 where id = $1"#)
            .bind(&id)
            .bind(midnight)
            .bind((midnight - started).num_seconds() as i32)
            .execute(db)
            .await?;
        let mut from = midnight;
        let mut n = 0;
        while from < ended && n < 14 {
            let next = local_midnight(local_date(from) + Duration::days(1));
            let to = if next < ended { next } else { ended };
            let sec = (to - from).num_seconds();
            if sec >= 60 {
                sqlx::query(
                    r#"insert into "TimeEntry" (id, "userId", "taskId", "startedAt", "endedAt", "durationSec", note, billable, source, "createdAt")
                       values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)"#,
                )
                .bind(util::new_id())
                .bind(user_id)
                .bind(&task)
                .bind(from)
                .bind(to)
                .bind(sec as i32)
                .bind(&note)
                .bind(billable)
                .bind(&source)
                .bind(now)
                .execute(db)
                .await?;
                n += 1;
            }
            from = next;
        }
        return Ok(true);
    }
    sqlx::query(r#"update "TimeEntry" set "endedAt" = $2, "durationSec" = $3 where id = $1"#)
        .bind(&id)
        .bind(ended)
        .bind((ended - started).num_seconds().max(0) as i32)
        .execute(db)
        .await?;
    Ok(true)
}

// ---------- security audit log (src/lib/audit-core.ts) ----------

/// Append one event to the hash-chained SecurityEvent log, in the same format as the Next app so either can verify
/// the chain. Never fails the action it records: errors are only logged.
pub async fn audit(db: &sqlx::PgPool, action: &str, category: &str, actor: Option<(&str, &str)>, target: Option<(&str, &str)>, detail: Option<&str>) {
    use sha2::{Digest, Sha256};
    let clip = |s: Option<&str>, n: usize| s.map(|s| s.chars().map(|c| if (c as u32) < 0x20 { ' ' } else { c }).take(n).collect::<String>());
    let r: Result<(), sqlx::Error> = async {
        let mut tx = db.begin().await?;
        // One writer at a time keeps the chain linear.
        sqlx::query("select pg_advisory_xact_lock(731100417)").execute(&mut *tx).await?;
        let last: Option<(String, NaiveDateTime)> = sqlx::query_as(r#"select hash, "createdAt" from "SecurityEvent" order by "createdAt" desc, id desc limit 1"#)
            .fetch_optional(&mut *tx)
            .await?;
        // Millisecond precision (the column's), strictly after the previous row.
        let now = util::now();
        let mut created = now - Duration::nanoseconds((now.and_utc().timestamp_subsec_nanos() % 1_000_000) as i64);
        if let Some((_, at)) = &last {
            if created <= *at {
                created = *at + Duration::milliseconds(1);
            }
        }
        let (actor_id, actor_name) = (actor.map(|a| a.0.to_string()), clip(actor.map(|a| a.1), 120));
        let (target_id, target_label) = (clip(target.map(|t| t.0).filter(|i| !i.is_empty()), 64), clip(target.and_then(|t| Some(t.1).filter(|l| !l.is_empty())), 160));
        let detail = clip(detail, 500);
        let prev = last.map(|l| l.0).unwrap_or_else(|| "0".repeat(64));
        let line = [
            prev.as_str(), action, actor_id.as_deref().unwrap_or(""), target_id.as_deref().unwrap_or(""), detail.as_deref().unwrap_or(""), "",
            &created.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string(),
        ]
        .join("|");
        let hash: String = Sha256::digest(line.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
        sqlx::query(
            r#"insert into "SecurityEvent" (id, "createdAt", action, category, "actorId", "actorName", "targetId", "targetLabel", detail, ip, "userAgent", "prevHash", hash)
               values ($1, $2, $3, $4, $5, $6, $7, $8, $9, null, null, $10, $11)"#,
        )
        .bind(util::new_id()).bind(created).bind(action).bind(category).bind(&actor_id).bind(&actor_name)
        .bind(&target_id).bind(&target_label).bind(&detail).bind(&prev).bind(&hash)
        .execute(&mut *tx)
        .await?;
        tx.commit().await
    }
    .await;
    if let Err(e) = r {
        eprintln!("[audit] failed to record {action}: {e}");
    }
}

/// Pay-period capacity, the same on Track, Timesheet and Team: working days (no weekends or bank holidays) in the
/// 14 days from `start`, times the daily goal, minus approved time off.
pub fn period_capacity(start: NaiveDate, weekly_goal_h: f64, leave_sec: i64) -> i64 {
    let days = (0..14).filter(|i| crate::leave::is_working_day(start + Duration::days(*i))).count() as i64;
    (days * (weekly_goal_h / 5.0 * 3600.0) as i64 - leave_sec).max(0)
}

/// "32:00 of 48:00 · 4 d leave": worked time against capacity, with time off beside it.
pub fn period_line(worked: i64, capacity: i64, leave_sec: i64, weekly_goal_h: f64) -> String {
    let h = |s: i64| format!("{}:{:02}", s / 3600, (s % 3600) / 60);
    let day = (weekly_goal_h / 5.0 * 3600.0).max(1.0);
    let leave = if leave_sec > 0 { format!(" · {} d leave", ((leave_sec as f64 / day) * 10.0).round() / 10.0) } else { String::new() };
    format!("{} of {}{leave}", h(worked), h(capacity))
}
