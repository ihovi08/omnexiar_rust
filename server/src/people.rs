//! People → Members (src/app/(app)/team/page.tsx, getTeamAdmin in src/lib/team.ts, src/components/team/TeamTable.tsx
//! and InvitePanel.tsx). The actions are setRole / setActive / createInvites / resendInvite / revokeInvite
//! (src/lib/actions/auth.ts), setTitle / setManager (src/lib/actions/team.ts) and adminResetMfa (src/lib/actions/mfa.ts).
//!
//! Invitations are emailed (team-invites.ts, always Omnexiar-branded). With DEV_INVITE_LINKS=1 and no SMTP (local
//! demos only) the email goes to the server log and the link is also shown to the owner, like the Next app's
//! development mode; the link is never shown when email works.
use crate::shared::{audit, local_midnight, week_start};
use crate::team::scope_user_ids;
use crate::{auth::Me, util, ApiError, ApiResult, Shared};
use axum::{extract::{Path, State}, Json};
use chrono::{Duration, Local, NaiveDateTime};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

const ROLES: [&str; 4] = ["ADMIN", "MANAGER", "FINANCE", "MEMBER"];

fn require_admin(me: &Me) -> Result<(), ApiError> {
    if me.role == "ADMIN" { Ok(()) } else { Err(ApiError::forbidden("Only owners can do that.")) }
}
fn role_lower(r: &str) -> String { r.to_lowercase() }

fn group3(n: i64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 { out.push(','); }
        out.push(ch);
    }
    out
}
/// money(cents, currency, true): en-GB currency with two decimals.
fn money2(cents: i64, cur: &str) -> String {
    let a = cents.abs();
    let n = format!("{}.{:02}", group3(a / 100), a % 100);
    let body = match cur { "GBP" => format!("£{n}"), "EUR" => format!("€{n}"), "USD" => format!("US${n}"), c => format!("{c}\u{a0}{n}") };
    if cents < 0 { format!("-{body}") } else { body }
}

async fn modules_on(state: &Shared, key: &str) -> Result<bool, ApiError> {
    let row: Option<(String,)> = sqlx::query_as(r#"select value from "WorkspaceSetting" where key = 'modules'"#).fetch_optional(&state.db).await?;
    Ok(row.and_then(|(v,)| serde_json::from_str::<HashMap<String, bool>>(&v).ok()).and_then(|m| m.get(key).copied()).unwrap_or(true))
}

// ───────────── Members page ─────────────

pub async fn people(State(state): State<Shared>, me: Me) -> ApiResult<Value> {
    // People is for owners, managers and Finance.
    if !matches!(me.role.as_str(), "ADMIN" | "MANAGER" | "FINANCE") {
        return Err(ApiError::forbidden("People is for owners, managers and Finance."));
    }
    let admin = me.role == "ADMIN";
    let can_pay = admin || me.role == "FINANCE";
    let now = util::now();
    type U = (String, String, String, Option<String>, String, String, bool, Option<NaiveDateTime>, Option<String>, Option<String>);
    let users: Vec<U> = sqlx::query_as(
        r#"select u.id, u.name, u.email, u.title, u.role, u."avatarColor", u.active, u."totpEnabledAt", u."managerId", m.name
           from "User" u left join "User" m on m.id = u."managerId"
           where u.role <> 'CLIENT' and ($1 or u.active) order by u.name"#,
    ).bind(admin).fetch_all(&state.db).await?;
    let ids: Vec<String> = users.iter().map(|u| u.0.clone()).collect();

    // Hours this week (Monday start), running timers included; only for people in my scope.
    let ws = local_midnight(week_start(Local::now().date_naive()));
    let we = ws + Duration::days(7);
    let entries: Vec<(String, NaiveDateTime, Option<NaiveDateTime>, i32)> = sqlx::query_as(
        r#"select "userId", "startedAt", "endedAt", "durationSec" from "TimeEntry" where "userId" = any($1) and "startedAt" >= $2 and "startedAt" < $3"#,
    ).bind(&ids).bind(ws).bind(we).fetch_all(&state.db).await?;
    let mut week: HashMap<String, i64> = HashMap::new();
    for (u, s, e, d) in &entries {
        *week.entry(u.clone()).or_insert(0) += if e.is_some() { *d as i64 } else { (now - *s).num_seconds().max(0) };
    }
    let running: HashSet<String> = sqlx::query_as::<_, (String,)>(r#"select distinct "userId" from "TimeEntry" where "userId" = any($1) and "endedAt" is null"#)
        .bind(&ids).fetch_all(&state.db).await?.into_iter().map(|r| r.0).collect();
    let hours_for: HashSet<String> = if admin { ids.iter().cloned().collect() } else if me.role == "MANAGER" {
        scope_user_ids(&state, &me).await?.into_iter().collect()
    } else { [me.id.clone()].into_iter().collect() };

    // Open tasks: not archived, not in their board's last column, board not archived.
    let open: HashMap<String, i64> = sqlx::query_as::<_, (String, i64)>(
        r#"select t."assigneeId", count(*) from "Task" t join "Board" b on b.id = t."boardId"
           where t."archivedAt" is null and b."archivedAt" is null and t."assigneeId" = any($1)
             and t."columnId" <> coalesce((select c.id from "Column" c where c."boardId" = t."boardId" order by c.position desc limit 1), '')
           group by t."assigneeId""#,
    ).bind(&ids).fetch_all(&state.db).await?.into_iter().collect();

    let subk: HashSet<String> = sqlx::query_as::<_, (String,)>(r#"select "userId" from "Subcontractor" where "userId" = any($1)"#)
        .bind(&ids).fetch_all(&state.db).await?.into_iter().map(|r| r.0).collect();

    // Pay rate in force today and bank summaries: owners and Finance only.
    let mut rates: HashMap<String, String> = HashMap::new();
    let mut banks: HashMap<String, String> = HashMap::new();
    let (mut wise_ready, mut home, mut bank_cur) = (false, String::from("GBP"), HashMap::<String, String>::new());
    if can_pay {
        let rows: Vec<(String, i32, String, NaiveDateTime)> = sqlx::query_as(
            r#"select "userId", "rateCents", currency, "effectiveFrom" from "HourlyRate" where "userId" = any($1) and "effectiveFrom" <= $2
               order by "effectiveFrom" desc, "createdAt" desc"#,
        ).bind(&ids).bind(now).fetch_all(&state.db).await?;
        for (u, c, cur, from) in rows {
            rates.entry(u).or_insert_with(|| {
                let d = chrono::TimeZone::from_utc_datetime(&Local, &from).date_naive();
                format!("{} / h from {}", money2(c as i64, &cur), d.format("%-d %b"))
            });
        }
        for (u, s) in sqlx::query_as::<_, (String, String)>(r#"select "userId", "bankSummary" from "PayeeAccount" where "userId" = any($1)"#)
            .bind(&ids).fetch_all(&state.db).await? { banks.insert(u, s); }
        // === wise === the bank details button (Wise connected) and the account's currency.
        wise_ready = crate::wise_api::ready(&state.db).await;
        home = crate::finance::home_currency(&state.db).await?;
        for (u, c) in sqlx::query_as::<_, (String, String)>(r#"select "userId", "bankCurrency" from "PayeeAccount" where "userId" = any($1)"#)
            .bind(&ids).fetch_all(&state.db).await? { bank_cur.insert(u, c); }
    }

    let rank = |r: &str| ROLES.iter().position(|x| *x == r).unwrap_or(9);
    let mut ordered: Vec<&U> = users.iter().collect();
    // You first, then owners, managers, Finance and members (by name within a role).
    ordered.sort_by_key(|u| (u.0 != me.id, rank(&u.4)));
    let people: Vec<Value> = ordered.iter().map(|u| {
        let id = &u.0;
        let is_subk = subk.contains(id);
        json!({
            "id": id, "name": u.1, "email": u.2, "title": u.3, "role": u.4, "avatarColor": u.5, "active": u.6,
            "mfa": if admin { Some(u.7.is_some()) } else { None },
            "managerId": if admin { u.8.clone() } else { None },
            "managerName": if admin { u.9.clone() } else { None },
            "tasks": open.get(id).copied().unwrap_or(0),
            "weekSec": if hours_for.contains(id) { Some(week.get(id).copied().unwrap_or(0)) } else { None },
            "online": running.contains(id),
            "subcontractor": is_subk,
            "payRate": if can_pay { rates.get(id).cloned() } else { None },
            "payee": if can_pay && !is_subk { Some(json!({ "summary": banks.get(id), "wise": wise_ready, "currency": bank_cur.get(id).unwrap_or(&home) })) } else { None },
        })
    }).collect();
    let managers: Vec<Value> = users.iter().filter(|u| u.6 && (u.4 == "MANAGER" || u.4 == "ADMIN")).map(|u| json!({ "id": u.0, "name": u.1 })).collect();
    let invites: Vec<Value> = if admin {
        sqlx::query_as::<_, (String, String, String, NaiveDateTime)>(
            r#"select id, email, role, "expiresAt" from "Invite" where "usedAt" is null and "expiresAt" > $1 and role <> 'CLIENT' order by "createdAt" desc"#,
        ).bind(now).fetch_all(&state.db).await?.into_iter()
            .map(|(id, email, role, exp)| json!({ "id": id, "email": email, "role": role, "expiresIn": distance((exp - now).num_seconds()) }))
            .collect()
    } else { vec![] };
    let clients_tab = me.privileged() || (can_pay && modules_on(&state, "invoicing").await?);
    Ok(Json(json!({
        "me": me.id, "canManage": admin, "canPay": can_pay, "clientsTab": clients_tab, "subkTab": can_pay,
        "people": people, "managers": managers, "invites": invites,
        "devLinks": show_links(&state.db).await,
    })))
}

/// formatDistanceToNowStrict ("6 days", "23 hours", "5 minutes").
fn distance(sec: i64) -> String {
    let s = sec.max(0);
    let plural = |n: i64, u: &str| format!("{n} {u}{}", if n == 1 { "" } else { "s" });
    if s < 60 { return plural(s, "second"); }
    let m = (s as f64 / 60.0).round() as i64;
    if m < 60 { return plural(m, "minute"); }
    let h = (s as f64 / 3600.0).round() as i64;
    if h < 24 { return plural(h, "hour"); }
    plural((s as f64 / 86400.0).round() as i64, "day")
}

// ───────────── Member drawer actions ─────────────

#[derive(Deserialize)]
pub struct RoleBody { role: String }

pub async fn set_role(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<RoleBody>) -> ApiResult<Value> {
    require_admin(&me)?;
    if !ROLES.contains(&b.role.as_str()) { return Err(ApiError::bad("Invalid role")); }
    if id == me.id && b.role != "ADMIN" {
        let (n,): (i64,) = sqlx::query_as(r#"select count(*) from "User" where role = 'ADMIN' and active"#).fetch_one(&state.db).await?;
        if n <= 1 { return Err(ApiError::bad("The workspace needs at least one owner")); }
    }
    let before: Option<(String, String)> = sqlx::query_as(r#"select role, name from "User" where id = $1 and role <> 'CLIENT'"#).bind(&id).fetch_optional(&state.db).await?;
    let Some((old, name)) = before else { return Err(ApiError::not_found("User not found")) };
    if old == b.role { return Ok(Json(json!({ "ok": true }))); }
    sqlx::query(r#"update "User" set role = $2 where id = $1"#).bind(&id).bind(&b.role).execute(&state.db).await?;
    // MCP tokens belong to owners; members and Finance can't approve anyone, so their reports are released.
    if b.role != "ADMIN" {
        sqlx::query(r#"update "McpToken" set "revokedAt" = $2 where "userId" = $1 and "revokedAt" is null"#).bind(&id).bind(util::now()).execute(&state.db).await?;
    }
    if b.role == "MEMBER" || b.role == "FINANCE" {
        sqlx::query(r#"update "User" set "managerId" = null where "managerId" = $1"#).bind(&id).execute(&state.db).await?;
    }
    audit(&state.db, "ROLE_CHANGED", "PEOPLE", Some((&me.id, &me.name)), Some((&id, &name)), Some(&format!("{} → {}", role_lower(&old), role_lower(&b.role)))).await;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct ManagerBody { #[serde(rename = "managerId")] manager_id: Option<String> }

pub async fn set_manager(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<ManagerBody>) -> ApiResult<Value> {
    require_admin(&me)?;
    let mid = b.manager_id.filter(|m| !m.is_empty());
    if mid.as_deref() == Some(id.as_str()) { return Err(ApiError::bad("Someone can't be their own manager")); }
    let user: Option<(String, Option<String>)> = sqlx::query_as(r#"select name, "managerId" from "User" where id = $1"#).bind(&id).fetch_optional(&state.db).await?;
    let Some((name, current)) = user else { return Err(ApiError::bad("Unknown person")) };
    let mut mgr_name = None;
    if let Some(m) = &mid {
        let row: Option<(String, bool, Option<String>, String)> = sqlx::query_as(r#"select role, active, "managerId", name from "User" where id = $1"#).bind(m).fetch_optional(&state.db).await?;
        let Some((role, _, their_mgr, mname)) = row.filter(|r| r.1) else { return Err(ApiError::bad("Unknown manager")) };
        if role != "MANAGER" && role != "ADMIN" { return Err(ApiError::bad("Only a manager or owner can approve timesheets")); }
        if their_mgr.as_deref() == Some(id.as_str()) { return Err(ApiError::bad("That would make them manage each other")); }
        mgr_name = Some(mname);
    }
    if current == mid { return Ok(Json(json!({ "ok": "Manager updated." }))); }
    sqlx::query(r#"update "User" set "managerId" = $2 where id = $1"#).bind(&id).bind(&mid).execute(&state.db).await?;
    let detail = mgr_name.map(|n| format!("now reports to {n}")).unwrap_or_else(|| "no manager".into());
    audit(&state.db, "MANAGER_CHANGED", "PEOPLE", Some((&me.id, &me.name)), Some((&id, &name)), Some(&detail)).await;
    Ok(Json(json!({ "ok": "Manager updated." })))
}

#[derive(Deserialize)]
pub struct TitleBody { title: String }

pub async fn set_title(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<TitleBody>) -> ApiResult<Value> {
    require_admin(&me)?;
    let t: Option<String> = Some(b.title.trim().chars().take(80).collect::<String>()).filter(|s| !s.is_empty());
    let user: Option<(String, Option<String>)> = sqlx::query_as(r#"select name, title from "User" where id = $1 and role <> 'CLIENT'"#).bind(&id).fetch_optional(&state.db).await?;
    let Some((name, current)) = user else { return Err(ApiError::bad("Unknown person")) };
    if current == t { return Ok(Json(json!({ "ok": "Job title updated." }))); }
    sqlx::query(r#"update "User" set title = $2 where id = $1"#).bind(&id).bind(&t).execute(&state.db).await?;
    let detail = format!("job title: {}", t.as_deref().unwrap_or("none"));
    audit(&state.db, "TITLE_CHANGED", "PEOPLE", Some((&me.id, &me.name)), Some((&id, &name)), Some(&detail)).await;
    Ok(Json(json!({ "ok": "Job title updated." })))
}

#[derive(Deserialize)]
pub struct ActiveBody { active: bool }

pub async fn set_active(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<ActiveBody>) -> ApiResult<Value> {
    require_admin(&me)?;
    if id == me.id { return Err(ApiError::bad("You can't deactivate your own account")); }
    // Deactivating signs them out everywhere (sessionVersion), releases their reports and revokes their MCP tokens.
    let row: Option<(String,)> = sqlx::query_as(
        r#"update "User" set active = $2, "sessionVersion" = "sessionVersion" + case when $2 then 0 else 1 end
           where id = $1 and role <> 'CLIENT' returning name"#,
    ).bind(&id).bind(b.active).fetch_optional(&state.db).await?;
    let Some((name,)) = row else { return Err(ApiError::not_found("User not found")) };
    if !b.active {
        sqlx::query(r#"update "User" set "managerId" = null where "managerId" = $1"#).bind(&id).execute(&state.db).await?;
        sqlx::query(r#"update "McpToken" set "revokedAt" = $2 where "userId" = $1 and "revokedAt" is null"#).bind(&id).bind(util::now()).execute(&state.db).await?;
    }
    let action = if b.active { "USER_REACTIVATED" } else { "USER_DEACTIVATED" };
    audit(&state.db, action, "PEOPLE", Some((&me.id, &me.name)), Some((&id, &name)), None).await;
    Ok(Json(json!({ "ok": true })))
}

pub async fn reset_mfa(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    require_admin(&me)?;
    if id == me.id { return Err(ApiError::bad("Use your own recovery codes, or ask another owner")); }
    let row: Option<(String,)> = sqlx::query_as(
        r#"update "User" set "totpSecretEnc" = null, "totpPendingEnc" = null, "totpEnabledAt" = null, "totpLastStep" = null,
           "sessionVersion" = "sessionVersion" + 1 where id = $1 and role <> 'CLIENT' returning name"#,
    ).bind(&id).fetch_optional(&state.db).await?;
    let Some((name,)) = row else { return Err(ApiError::not_found("User not found")) };
    sqlx::query(r#"delete from "RecoveryCode" where "userId" = $1"#).bind(&id).execute(&state.db).await?;
    audit(&state.db, "MFA_RESET", "SECURITY", Some((&me.id, &me.name)), Some((&id, &name)), None).await;
    if let Some(to) = crate::mail_alerts::email_of(&state.db, &id).await { crate::mail_alerts::mfa_reset(&state.db, to, &me.name); }
    Ok(Json(json!({ "ok": true })))
}

// ───────────── Invitations ─────────────

/// Show invite links on screen: local demos without SMTP only.
async fn show_links(db: &sqlx::PgPool) -> bool { crate::mail::dev() && !crate::mail::ready(db).await }

fn valid_email(e: &str) -> bool {
    let Some((local, domain)) = e.split_once('@') else { return false };
    !local.is_empty() && !domain.contains('@') && e.len() <= 254 && !e.chars().any(char::is_whitespace)
        && domain.split('.').count() >= 2 && domain.split('.').all(|p| !p.is_empty())
}

/// issueTeamInvite: supersedes older open invites for the address; single-use, 7 days; emails it; returns the link.
pub(crate) async fn issue(state: &Shared, me: &Me, email: &str, role: &str) -> Result<String, ApiError> { issue_as(state, me, email, role, false).await }

pub(crate) async fn issue_as(state: &Shared, me: &Me, email: &str, role: &str, as_subcontractor: bool) -> Result<String, ApiError> {
    use base64::Engine;
    use rand::RngCore;
    use sha2::{Digest, Sha256};
    let mut raw = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut raw);
    let token = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(raw);
    let hash = Sha256::digest(token.as_bytes()).iter().map(|b| format!("{b:02x}")).collect::<String>();
    let now = util::now();
    sqlx::query(r#"update "Invite" set "expiresAt" = $2 where email = $1 and "usedAt" is null"#).bind(email).bind(now).execute(&state.db).await?;
    let invite_id = util::new_id();
    sqlx::query(r#"insert into "Invite" (id, email, role, "tokenHash", "invitedById", "expiresAt", "createdAt") values ($1, $2, $3, $4, $5, $6, $7)"#)
        .bind(&invite_id).bind(email).bind(role).bind(&hash).bind(&me.id).bind(now + Duration::days(7)).bind(now)
        .execute(&state.db).await?;
    let link = format!("{}/register?invite={token}", util::app_url());
    // Team invites are always Omnexiar-branded (never a client's trading name).
    let text = if as_subcontractor {
        format!("{} invited you to work with the team on Omnexiar as a contractor: you’ll use boards, chat and time tracking like a member, and send your invoices in the app.", me.name)
    } else {
        format!("{} invited you to join the Omnexiar workspace as {}.", me.name, role.to_lowercase())
    };
    let body = crate::mail::Email::new("Join your team on Omnexiar").kicker("Team invite").p(text).button("Create your account", link.clone()).after("The link works once and is valid for 7 days.");
    if let Err(e) = crate::mail::send(&state.db, email, &format!("{} invited you to Omnexiar", me.name), body, crate::mail::Opts::brand(crate::mail::omnexiar())).await {
        // No email went out: drop the invite so the list does not show a pending invitation nobody received.
        eprintln!("[invite] email failed: {e}");
        sqlx::query(r#"delete from "Invite" where id = $1"#).bind(&invite_id).execute(&state.db).await.ok();
        return Err(ApiError::bad(format!("Couldn't email {email}. Try again.")));
    }
    let detail = if as_subcontractor { "as contractor (member)".to_string() } else { format!("as {}", role_lower(role)) };
    audit(&state.db, "INVITE_SENT", "PEOPLE", Some((&me.id, &me.name)), Some(("", email)), Some(&detail)).await;
    Ok(link)
}

#[derive(Deserialize)]
pub struct InviteRow { email: String, role: Option<String> }
#[derive(Deserialize)]
pub struct InvitesBody { rows: Vec<InviteRow> }

pub async fn create_invites(State(state): State<Shared>, me: Me, Json(b): Json<InvitesBody>) -> ApiResult<Value> {
    require_admin(&me)?;
    if b.rows.is_empty() { return Err(ApiError::bad("Add at least one email")); }
    if b.rows.len() > 50 { return Err(ApiError::bad("Invite up to 50 people at a time")); }
    let mut seen = HashSet::new();
    let mut rows: Vec<(String, String)> = vec![];
    for r in b.rows {
        let email = r.email.trim().to_lowercase();
        if !valid_email(&email) { return Err(ApiError::bad("Enter a valid email")); }
        let role = r.role.unwrap_or_else(|| "MEMBER".into());
        if !ROLES.contains(&role.as_str()) { return Err(ApiError::bad("Invalid role")); }
        if seen.insert(email.clone()) { rows.push((email, role)); }
    }
    let domains: Vec<String> = std::env::var("ALLOWED_EMAIL_DOMAINS").unwrap_or_default().split(',').map(|d| d.trim().to_lowercase()).filter(|d| !d.is_empty()).collect();
    if !domains.is_empty() {
        let bad: Vec<&str> = rows.iter().filter(|r| !domains.iter().any(|d| r.0.rsplit('@').next() == Some(d.as_str()))).map(|r| r.0.as_str()).collect();
        if !bad.is_empty() { return Err(ApiError::bad(format!("Only {} addresses can be invited ({}).", domains.join(", "), bad.join(", ")))); }
    }
    let emails: Vec<String> = rows.iter().map(|r| r.0.clone()).collect();
    let taken: HashSet<String> = sqlx::query_as::<_, (String,)>(r#"select lower(email) from "User" where lower(email) = any($1)"#)
        .bind(&emails).fetch_all(&state.db).await?.into_iter().map(|r| r.0).collect();
    let fresh: Vec<&(String, String)> = rows.iter().filter(|r| !taken.contains(&r.0)).collect();
    if fresh.is_empty() {
        return Err(ApiError::bad(if rows.len() == 1 { "That person already has an account." } else { "Everyone listed already has an account." }));
    }
    let mut links = vec![];
    for (email, role) in &fresh { links.push(issue(&state, &me, email, role).await?); }
    let links: Vec<String> = if show_links(&state.db).await { links } else { vec![] };
    let skipped = rows.len() - fresh.len();
    let head = if fresh.len() == 1 { format!("Invitation sent to {}", fresh[0].0) } else { format!("{} invitations sent", fresh.len()) };
    let tail = if skipped > 0 { format!(" · {skipped} already {} an account", if skipped == 1 { "has" } else { "have" }) } else { String::new() };
    Ok(Json(json!({ "ok": format!("{head}{tail}."), "links": links })))
}

pub async fn resend_invite(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    require_admin(&me)?;
    let inv: Option<(String, String, Option<NaiveDateTime>)> = sqlx::query_as(r#"select email, role, "usedAt" from "Invite" where id = $1"#)
        .bind(id.chars().take(40).collect::<String>()).fetch_optional(&state.db).await?;
    let Some((email, role, None)) = inv.filter(|i| i.1 != "CLIENT") else { return Err(ApiError::bad("Invitation not found")) };
    let (n,): (i64,) = sqlx::query_as(r#"select count(*) from "User" where lower(email) = lower($1)"#).bind(&email).fetch_one(&state.db).await?;
    if n > 0 { return Err(ApiError::bad("That person already has an account.")); }
    let link = issue(&state, &me, &email, &role).await?;
    let links: Vec<String> = if show_links(&state.db).await { vec![link] } else { vec![] };
    Ok(Json(json!({ "ok": true, "links": links })))
}

pub async fn revoke_invite(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    require_admin(&me)?;
    let inv: Option<(String, Option<NaiveDateTime>)> = sqlx::query_as(r#"select email, "usedAt" from "Invite" where id = $1"#).bind(&id).fetch_optional(&state.db).await?;
    sqlx::query(r#"update "Invite" set "expiresAt" = $2 where id = $1 and "usedAt" is null"#).bind(&id).bind(util::now()).execute(&state.db).await?;
    if let Some((email, None)) = inv {
        audit(&state.db, "INVITE_REVOKED", "PEOPLE", Some((&me.id, &me.name)), Some(("", &email)), None).await;
    }
    Ok(Json(json!({ "ok": true })))
}
