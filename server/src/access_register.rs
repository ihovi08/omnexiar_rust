//! /register: accepting a team or client-portal invitation, and claiming an empty workspace
//! (src/app/(auth)/register/page.tsx, RegisterForm.tsx; lib/actions/auth.ts register(); lib/password-policy.ts;
//! lib/session-start.ts). Registration is invite-only: an invite is single use, valid for 7 days, and only for the
//! address it was sent to. The very first account becomes the owner; outside development that needs the one-time
//! BOOTSTRAP_TOKEN link (?invite=<token>), so nobody else can claim an empty workspace first.
use crate::{auth, contracts, util, ApiError, ApiResult, Shared};
use axum::{
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use axum_extra::extract::cookie::CookieJar;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

const AVATAR_COLORS: [&str; 4] = ["#6AA8F8", "#B79BFF", "#5FD0D8", "#FFA58C"];
const NEED_INVITE: &str = "A valid invitation is required to join this workspace. Ask an owner to invite you.";

pub(crate) fn sha256_hex(s: &str) -> String { Sha256::digest(s.as_bytes()).iter().map(|b| format!("{b:02x}")).collect() }

/// NODE_ENV !== "production" in the Next app. The Rust server counts as production unless it is told it is a local
/// build (NODE_ENV=development, or DEV_INVITE_LINKS=1 for local demos).
pub(crate) fn development() -> bool {
    std::env::var("NODE_ENV").map(|v| v == "development").unwrap_or(false) || std::env::var("DEV_INVITE_LINKS").map(|v| v == "1").unwrap_or(false)
}

/// bootstrapAllowed(): the link's token against BOOTSTRAP_TOKEN (24+ characters), in constant time.
fn bootstrap_allowed(token: &str) -> bool {
    let expected = std::env::var("BOOTSTRAP_TOKEN").unwrap_or_default();
    if expected.chars().count() < 24 || token.is_empty() { return false; }
    let (a, b) = (Sha256::digest(token.as_bytes()), Sha256::digest(expected.as_bytes()));
    bool::from(a.ct_eq(&b))
}

// ───────────── password-policy.ts and the form's checks ─────────────

/// containsEmailName(): the local part of the email (3+ characters) must not appear in the password.
#[allow(dead_code)] // kept with the policy it belongs to; register() uses the stricter check of the Next action
pub(crate) fn contains_email_name(password: &str, email: &str) -> bool {
    let name = email.split('@').next().unwrap_or("").to_lowercase();
    name.chars().count() >= 3 && password.to_lowercase().contains(&name)
}

/// z.string().email(): zod's address pattern (no leading dot, no "..", a dotted domain ending in 2+ letters).
pub(crate) fn valid_email(e: &str) -> bool {
    if e.contains("..") { return false; }
    let Some((local, domain)) = e.split_once('@') else { return false };
    if local.is_empty() || local.starts_with('.') || domain.contains('@') { return false; }
    if !local.chars().all(|c| c.is_ascii_alphanumeric() || "_'+-.".contains(c)) { return false; }
    if !local.chars().last().is_some_and(|c| c.is_ascii_alphanumeric() || "_+-".contains(c)) { return false; }
    let labels: Vec<&str> = domain.split('.').collect();
    if labels.len() < 2 { return false; }
    let (tld, rest) = labels.split_last().unwrap();
    tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_alphabetic())
        && rest.iter().all(|l| l.chars().next().is_some_and(|c| c.is_ascii_alphanumeric()) && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
}

fn too_long(n: usize) -> String { format!("String must contain at most {n} character(s)") }

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct RegisterIn { name: String, title: String, email: String, password: String, invite: String }

/// RegisterSchema, first problem first (name, email, password, title, invite).
fn check(b: &RegisterIn) -> Result<(String, String, Option<String>), String> {
    let name = b.name.trim().to_string();
    if name.chars().count() < 2 { return Err("Please enter your full name".into()); }
    if name.chars().count() > 80 { return Err(too_long(80)); }
    let email = b.email.trim().to_lowercase();
    if !valid_email(&email) { return Err("Enter a valid email".into()); }
    if email.chars().count() > 254 { return Err(too_long(254)); }
    if let Some(p) = crate::settings_account::password_problem(&b.password) { return Err(p.into()); }
    let title = b.title.trim().to_string();
    if title.chars().count() > 80 { return Err(too_long(80)); }
    if b.invite.chars().count() > 200 { return Err(too_long(200)); }
    Ok((name, email, Some(title).filter(|t| !t.is_empty())))
}

// ───────────── the page ─────────────

#[derive(Deserialize)]
pub struct PageQ { invite: Option<String> }

fn invited_as(role: &str) -> &'static str {
    match role { "ADMIN" => "an owner", "MANAGER" => "a manager", "FINANCE" => "Finance", _ => "a member" }
}

/// GET /api/auth/register?invite= — which screen /register shows: "required" (no invitation), "invalid" (unknown,
/// used or expired link) or "form" (the invited email read-only, and who invited them as what).
pub async fn page(State(state): State<Shared>, Query(q): Query<PageQ>) -> ApiResult<Value> {
    let db = &state.db;
    let invite = q.invite.unwrap_or_default();
    let empty: i64 = sqlx::query_scalar(r#"select count(*) from "User""#).fetch_one(db).await?;
    let empty = empty == 0;
    let bootstrap = empty && (development() || bootstrap_allowed(&invite));
    let token: String = invite.chars().take(200).collect();
    type Inv = (String, String, Option<chrono::NaiveDateTime>, chrono::NaiveDateTime, Option<String>);
    let inv: Option<Inv> = if !token.is_empty() && !empty {
        sqlx::query_as(r#"select email, role, "usedAt", "expiresAt", "clientOrgId" from "Invite" where "tokenHash" = $1"#)
            .bind(sha256_hex(&token)).fetch_optional(db).await?
    } else { None };
    let live = inv.filter(|i| i.2.is_none() && i.3 > util::now());
    if !bootstrap && (invite.is_empty() || empty) { return Ok(Json(json!({ "state": "required" }))); }
    if !bootstrap && live.is_none() { return Ok(Json(json!({ "state": "invalid" }))); }
    let client = live.as_ref().is_some_and(|l| l.1 == "CLIENT");
    // A client's invitation speaks in the name they know: their trading name, or Omnexiar when none is set.
    let mut brand = "Omnexiar".to_string();
    if let Some(org) = live.as_ref().filter(|_| client).and_then(|l| l.4.clone()) {
        let trading: Option<Option<String>> = sqlx::query_scalar(
            r#"select c."tradingNameId" from "ClientOrg" o join "Client" c on c.id = o."financeClientId" where o.id = $1"#,
        ).bind(&org).fetch_optional(db).await?;
        brand = contracts::brand_by_id(db, trading.flatten().as_deref()).await?.name;
    }
    Ok(Json(json!({
        "state": "form", "bootstrap": bootstrap, "client": client, "invite": token,
        "email": live.as_ref().map(|l| l.0.clone()),
        "invitedAs": live.as_ref().map(|l| invited_as(&l.1)).unwrap_or("a member"),
        "brandName": brand,
    })))
}

// ───────────── creating the account ─────────────

enum Fail { Msg(String), Db(sqlx::Error) }
impl From<sqlx::Error> for Fail { fn from(e: sqlx::Error) -> Self { Fail::Db(e) } }
fn msg(m: &str) -> Fail { Fail::Msg(m.into()) }

struct NewUser { id: String, role: String, version: i32, verified: bool, org: Option<String> }

/// The account itself, in one serializable transaction (so an invitation can't be spent twice).
async fn create(db: &sqlx::PgPool, name: &str, email: &str, title: Option<&str>, invite: &str, hash: &str) -> Result<NewUser, Fail> {
    let mut tx = db.begin().await?;
    sqlx::query("set transaction isolation level serializable").execute(&mut *tx).await?;
    let first: i64 = sqlx::query_scalar(r#"select count(*) from "User""#).fetch_one(&mut *tx).await?;
    let role: String;
    let (mut org, mut verified) = (None::<String>, false);
    if first > 0 {
        type Inv = (String, String, String, Option<chrono::NaiveDateTime>, chrono::NaiveDateTime, Option<String>);
        let inv: Option<Inv> = if invite.is_empty() { None } else {
            sqlx::query_as(r#"select id, email, role, "usedAt", "expiresAt", "clientOrgId" from "Invite" where "tokenHash" = $1"#)
                .bind(sha256_hex(invite)).fetch_optional(&mut *tx).await?
        };
        let Some((inv_id, inv_email, inv_role, used, expires, inv_org)) = inv else { return Err(msg(NEED_INVITE)) };
        if used.is_some() || expires < util::now() { return Err(msg(NEED_INVITE)); }
        if inv_email != email { return Err(msg("Use the email address the invitation was sent to.")); }
        let claimed = sqlx::query(r#"update "Invite" set "usedAt" = $2 where id = $1 and "usedAt" is null"#)
            .bind(&inv_id).bind(util::now()).execute(&mut *tx).await?;
        if claimed.rows_affected() != 1 { return Err(msg("This invitation has already been used.")); }
        role = inv_role;
        // Client invites carry their organisation; a CLIENT without one would see nothing, so refuse it.
        if role == "CLIENT" {
            let ok = match &inv_org {
                Some(o) => sqlx::query_scalar::<_, String>(r#"select id from "ClientOrg" where id = $1"#).bind(o).fetch_optional(&mut *tx).await?.is_some(),
                None => false,
            };
            if !ok { return Err(msg("This invitation is no longer valid. Ask your project contact for a new one.")); }
            org = inv_org;
        }
        verified = true; // the single-use invite link was delivered to this address
    } else {
        if !development() && !bootstrap_allowed(invite) { return Err(msg(NEED_INVITE)); }
        role = "ADMIN".into();
    }
    let existing: Option<(String, String, bool, Option<String>)> = sqlx::query_as(r#"select id, role, active, "clientOrgId" from "User" where email = $1"#)
        .bind(email).fetch_optional(&mut *tx).await?;
    let now = util::now();
    let user = match existing {
        // A portal account left behind by a deleted (or deactivated) client: the new client invite takes it over, with
        // the new organisation, a fresh password and no old sessions or 2FA.
        Some((id, old_role, active, old_org)) if role == "CLIENT" && old_role == "CLIENT" && (!active || old_org.is_none()) => {
            let version: i32 = sqlx::query_scalar(
                r#"update "User" set name = $2, title = $3, "passwordHash" = $4, "clientOrgId" = $5, active = true, "emailVerifiedAt" = $6,
                   "sessionVersion" = "sessionVersion" + 1, "failedLogins" = 0, "lockedUntil" = null,
                   "totpSecretEnc" = null, "totpPendingEnc" = null, "totpEnabledAt" = null, "totpLastStep" = null
                   where id = $1 returning "sessionVersion""#,
            ).bind(&id).bind(name).bind(title).bind(hash).bind(&org).bind(now).fetch_one(&mut *tx).await?;
            sqlx::query(r#"delete from "RecoveryCode" where "userId" = $1"#).bind(&id).execute(&mut *tx).await?;
            NewUser { id, role: role.clone(), version, verified: true, org: org.clone() }
        }
        Some(_) => return Err(msg("An account with this email already exists. Sign in instead.")),
        None => {
            let id = util::new_id();
            let color = AVATAR_COLORS[rand::random::<usize>() % AVATAR_COLORS.len()];
            sqlx::query(
                r#"insert into "User" (id, name, email, title, "passwordHash", role, "clientOrgId", "emailVerifiedAt", "avatarColor", "createdAt")
                   values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)"#,
            ).bind(&id).bind(name).bind(email).bind(title).bind(hash).bind(&role).bind(&org).bind(verified.then_some(now)).bind(color).bind(now)
                .execute(&mut *tx).await?;
            NewUser { id, role: role.clone(), version: 0, verified, org: org.clone() }
        }
    };
    tx.commit().await?;
    Ok(user)
}

/// After the account exists: channels, pending signatures and a contractor record waiting for this email.
async fn after_create(db: &sqlx::PgPool, u: &NewUser, email: &str) -> Result<(), sqlx::Error> {
    // Staff (subcontractors included) join public internal channels only; client-portal users join only channels
    // shared with their organisation. Nobody is put into private, direct or External chats automatically.
    if u.role == "CLIENT" {
        sqlx::query(r#"insert into "ChannelMember" ("channelId", "userId") select id, $1 from "Channel" where "clientOrgId" = $2 and not "isDirect" on conflict do nothing"#)
            .bind(&u.id).bind(u.org.as_deref().unwrap_or("-")).execute(db).await?;
    } else {
        sqlx::query(
            r#"insert into "ChannelMember" ("channelId", "userId") select c.id, $1 from "Channel" c
               where not c."isPrivate" and not c."isDirect" and c."clientOrgId" is null
                 and not exists (select 1 from "ChannelMember" m join "User" x on x.id = m."userId" where m."channelId" = c.id and x.role = 'CLIENT')
               on conflict do nothing"#,
        ).bind(&u.id).execute(db).await?;
    }
    // Only link pending signature requests to accounts whose email ownership is proven.
    if u.verified {
        sqlx::query(r#"update "Signer" set "userId" = $2 where email = $1 and "userId" is null"#).bind(email).bind(&u.id).execute(db).await?;
    }
    Ok(())
}

/// linkSubcontractorAccount(): a contractor an owner onboarded with this email gets this account (and is set up now if
/// their contract was signed before the account existed).
async fn link_subcontractor(db: &sqlx::PgPool, uid: &str, email: &str) -> Result<(), ApiError> {
    let s: Option<(String, Option<String>)> = sqlx::query_as(r#"select id, "contractId" from "Subcontractor" where email = $1 and "userId" is null and "endedAt" is null limit 1"#)
        .bind(email.to_lowercase()).fetch_optional(db).await?;
    let Some((sid, contract)) = s else { return Ok(()) };
    sqlx::query(r#"update "Subcontractor" set "userId" = $2, "updatedAt" = $3 where id = $1"#).bind(&sid).bind(uid).bind(util::now()).execute(db).await?;
    sqlx::query(r#"update "Signer" set "userId" = $2 where email = $1 and "userId" is null"#).bind(email.to_lowercase()).bind(uid).execute(db).await?;
    if let Some(cid) = contract {
        let _ = sqlx::query(r#"update "Subcontractor" set "setupAt" = null, "updatedAt" = $2 where id = $1"#).bind(&sid).bind(util::now()).execute(db).await;
        crate::subk::setup_from_signed(db, &cid).await?;
    }
    Ok(())
}

fn client_ip(h: &HeaderMap) -> String { h.get("x-real-ip").and_then(|v| v.to_str().ok()).unwrap_or("unknown").to_string() }

/// POST /api/auth/register — creates the account and signs it in (startSession). Errors are `{ error }` with 400/429.
pub async fn register(State(state): State<Shared>, jar: CookieJar, headers: HeaderMap, Json(b): Json<RegisterIn>) -> Result<Response, ApiError> {
    crate::settings_account::throttle(&format!("register:ip:{}", client_ip(&headers)), 5, 3600)?;
    let (name, email, title) = check(&b).map_err(ApiError::bad)?;
    if b.password.to_lowercase().contains(email.split('@').next().unwrap_or("")) {
        return Err(ApiError::bad("Password must not contain your email name"));
    }
    let password = b.password.clone();
    let hash = tokio::task::spawn_blocking(move || bcrypt::hash(password, 12)).await
        .map_err(|_| ApiError::bad("Could not create the account. Please try again."))?
        .map_err(|_| ApiError::bad("Could not create the account. Please try again."))?;
    let invite: String = b.invite.chars().take(200).collect();
    let user = match create(&state.db, &name, &email, title.as_deref(), &invite, &hash).await {
        Ok(u) => u,
        Err(Fail::Msg(m)) => return Err(ApiError::bad(m)),
        Err(Fail::Db(e)) => {
            eprintln!("[register] {e}");
            return Err(ApiError::bad("Could not create the account. Please try again."));
        }
    };
    if let Err(e) = after_create(&state.db, &user, &email).await {
        eprintln!("[register] after create: {e}");
        return Err(ApiError::bad("Could not create the account. Please try again."));
    }
    if user.role == "MEMBER" && user.verified {
        if let Err(e) = link_subcontractor(&state.db, &user.id, &email).await { eprintln!("[register] contractor link failed: {}", e.1); }
    }
    let jar = auth::start_session(&state, jar, &user.id, user.version, false);
    Ok((StatusCode::OK, jar, Json(json!({ "ok": true, "home": "/dashboard" }))).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(name: &str, email: &str, password: &str) -> RegisterIn {
        RegisterIn { name: name.into(), email: email.into(), password: password.into(), ..Default::default() }
    }

    #[test]
    fn emails_follow_zod() {
        for ok in ["a@b.co", "first.last+tag@sub.example.com", "o'neil@x-y.io", "a_b-c@d.org"] { assert!(valid_email(ok), "{ok}"); }
        for bad in ["", "a", "a@b", "a@b.c", ".a@b.co", "a.@b.co", "a..b@c.co", "a@b..co", "a@-b.co", "a b@c.co", "a@b@c.co", "a@b.c0"] {
            assert!(!valid_email(bad), "{bad}");
        }
    }

    #[test]
    fn form_checks_in_schema_order() {
        assert_eq!(check(&form("A", "bad", "short")).unwrap_err(), "Please enter your full name");
        assert_eq!(check(&form("Ann Lee", "bad", "short")).unwrap_err(), "Enter a valid email");
        assert_eq!(check(&form("Ann Lee", "ann@x.io", "short")).unwrap_err(), "Password must be at least 10 characters");
        assert_eq!(check(&form("Ann Lee", "ann@x.io", "onlyletterswords")).unwrap_err(), "Use letters plus at least one number or symbol");
        assert_eq!(check(&form("Ann Lee", "ann@x.io", &"a1".repeat(40))).unwrap_err(), "Password is too long (bcrypt uses the first 72 bytes)");
        let mut long = form("Ann Lee", "ann@x.io", "correct horse 1");
        long.title = "t".repeat(81);
        assert_eq!(check(&long).unwrap_err(), "String must contain at most 80 character(s)");
        let (n, e, t) = check(&form("  Ann Lee ", " Ann@X.io ", "correct horse 1")).unwrap();
        assert_eq!((n.as_str(), e.as_str(), t), ("Ann Lee", "ann@x.io", None));
    }

    #[test]
    fn email_name_rule() {
        assert!(contains_email_name("my-ANN-password1", "ann@x.io"));
        assert!(!contains_email_name("my-al-password1", "al@x.io"));
    }

    #[test]
    fn bootstrap_needs_a_long_matching_token() {
        std::env::set_var("BOOTSTRAP_TOKEN", "short");
        assert!(!bootstrap_allowed("short"));
        std::env::set_var("BOOTSTRAP_TOKEN", "0123456789abcdefghijklmnop");
        assert!(bootstrap_allowed("0123456789abcdefghijklmnop"));
        assert!(!bootstrap_allowed("0123456789abcdefghijklmnoq"));
        assert!(!bootstrap_allowed(""));
        std::env::remove_var("BOOTSTRAP_TOKEN");
    }
}
