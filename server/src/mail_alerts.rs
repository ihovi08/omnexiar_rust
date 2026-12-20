//! Security alert emails (lib/actions/auth.ts, password-reset.ts, client-account.ts, mfa.ts and login-core.ts), and the
//! best-effort money emails of staff-pay.ts, expenses.ts and subcontractors.ts.
//! All best effort: sent in the background, a mail outage never turns a finished change into an error.
use crate::mail::{self, Email, Opts};

const NOT_YOU: &str = "If this wasn't you, contact your workspace owner immediately.";

/// changePassword() and the client portal's changeClientPassword().
/// Portal clients are told to contact their project contact instead of the workspace owner.
pub fn password_changed(db: &sqlx::PgPool, to: String, client: bool) {
    mail::spawn(db, to, "Your {{brand}} password was changed".into(), Email::new("Your password was changed").kicker("Security alert")
        .p("Your {{brand}} password was just changed and other devices were signed out.")
        .after(if client { "If this wasn't you, contact your project contact immediately." } else { NOT_YOU }), Opts::default());
}

/// resetPassword(): after the emailed link was used.
pub fn password_reset(db: &sqlx::PgPool, to: String) {
    mail::spawn(db, to, "Your {{brand}} password was reset".into(), Email::new("Your password was reset").kicker("Security alert")
        .p("Your {{brand}} password was just reset and every device was signed out.").after(NOT_YOU), Opts::default());
}

/// confirmMfaSetup().
pub fn mfa_on(db: &sqlx::PgPool, to: String) {
    mail::spawn(db, to, "Two-factor authentication turned on".into(), Email::new("Two-factor authentication is on").kicker("Security alert")
        .p("Two-factor authentication is now on for your {{brand}} account.").after(NOT_YOU), Opts::default());
}

/// disableMfa().
pub fn mfa_off(db: &sqlx::PgPool, to: String) {
    mail::spawn(db, to, "Two-factor authentication turned off".into(), Email::new("Two-factor authentication is off").kicker("Security alert")
        .p("Two-factor authentication was turned off for your {{brand}} account and other devices were signed out.").after(NOT_YOU), Opts::default());
}

/// adminResetMfa().
pub fn mfa_reset(db: &sqlx::PgPool, to: String, admin_name: &str) {
    mail::spawn(db, to, "Your two-factor authentication was reset".into(), Email::new("Your two-factor authentication was reset").kicker("Security alert")
        .p(format!("{admin_name} reset two-factor authentication on your {{{{brand}}}} account. You'll be asked to set it up again at your next sign-in."))
        .after("If you didn't request this, contact them immediately."), Opts::default());
}

/// verifyLoginMfaCore(): a recovery code was used at sign-in.
pub fn recovery_code_used(db: &sqlx::PgPool, to: String, left: i64) {
    mail::spawn(db, to, "A recovery code was used to sign in".into(), Email::new("A recovery code was used to sign in").kicker("Security alert")
        .p(format!("A recovery code was used to sign in to your {{{{brand}}}} account. You have {left} left."))
        .after("If this wasn't you, change your password and contact your owner straight away."), Opts::default());
}

/// The email of an account (for the alerts above).
pub async fn email_of(db: &sqlx::PgPool, uid: &str) -> Option<String> {
    sqlx::query_scalar(r#"select email from "User" where id = $1"#).bind(uid).fetch_optional(db).await.ok().flatten()
}

// ───────────── Money emails (staff-pay.ts mailPerson, subcontractors.ts mailQuietly) ─────────────

/// One "Open in Omnexiar" email; best effort, in the background.
fn open_in_app(db: &sqlx::PgPool, to: String, subject: String, heading: String, paragraphs: &[String], href: &str) {
    let mut e = Email::new(heading);
    for p in paragraphs { e = e.p(p.clone()); }
    mail::spawn(db, to, subject, e.button("Open in Omnexiar", mail::abs_url(href)), Opts::default());
}

/// mailPerson(): to an active account by id; the subject is also the heading. Expense claims and pay.
pub async fn person(db: &sqlx::PgPool, uid: &str, subject: &str, paragraphs: &[String], href: &str) {
    let to: Option<String> = sqlx::query_scalar(r#"select email from "User" where id = $1 and active"#).bind(uid).fetch_optional(db).await.ok().flatten();
    if let Some(to) = to { open_in_app(db, to, subject.into(), subject.into(), paragraphs, href); }
}

/// mailQuietly() to every payer by id (a subcontractor invoice waiting for approval).
pub async fn payers(db: &sqlx::PgPool, ids: &[String], subject: &str, heading: &str, paragraphs: &[String], href: &str) {
    let to: Vec<String> = sqlx::query_scalar(r#"select email from "User" where id = any($1) and active"#).bind(ids).fetch_all(db).await.unwrap_or_default();
    for t in to { open_in_app(db, t, subject.into(), heading.into(), paragraphs, href); }
}

/// tellSubcontractor(): to the address on the subcontractor record, once they have an account.
pub async fn subcontractor(db: &sqlx::PgPool, sub_id: &str, title: &str, body: &str, href: &str) {
    let to: Option<String> = sqlx::query_scalar(r#"select email from "Subcontractor" where id = $1 and "userId" is not null"#).bind(sub_id).fetch_optional(db).await.ok().flatten();
    if let Some(to) = to { open_in_app(db, to, title.into(), title.into(), &[body.to_string()], href); }
}
