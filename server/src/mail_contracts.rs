//! Contract emails (src/lib/actions/contracts.ts): signature request and reminder, the signing code, declined, and
//! completed (to every signer with their sealed copy, and to the sender). Emails to people outside the team use the
//! contract's frozen "Trading as" brand (contractMailHint); the team gets Omnexiar.
use crate::mail::{self, Email, MailBrand, Opts};
use crate::util::app_url;

/// contractMailHint(): the frozen brand once the contract was sent; before that, the usual recipient rules.
async fn hint(db: &sqlx::PgPool, contract_id: &str) -> Opts {
    let snap: Option<Option<String>> = sqlx::query_scalar(r#"select "brandSnapshot" from "Contract" where id = $1"#).bind(contract_id).fetch_optional(db).await.ok().flatten();
    let brand = snap.flatten().and_then(|s| serde_json::from_str::<MailBrand>(&s).ok());
    Opts { client_brand: brand, ..Default::default() }
}

fn first(name: &str) -> &str { name.split_whitespace().next().unwrap_or("") }

/// inviteSigner(): Figma Email Templates → Signature request / Signing reminder.
pub async fn signer_invite(db: &sqlx::PgPool, signer_id: &str, name: &str, email: &str, token: &str, title: &str, from: &str, reminder: bool) -> Result<(), String> {
    let cid: Option<String> = sqlx::query_scalar(r#"select "contractId" from "Signer" where id = $1"#).bind(signer_id).fetch_optional(db).await.ok().flatten();
    let opts = match cid { Some(c) => hint(db, &c).await, None => Opts::default() };
    let body = Email::new(format!("Please sign \"{title}\""))
        .kicker(if reminder { "Signing reminder" } else { "Signature requested" })
        .greeting(format!("Hi {},", first(name)))
        .p(format!("{from} at {{{{brand}}}} has {} your electronic signature.", if reminder { "reminded you about" } else { "asked for" }))
        .fact("Document", title).fact("From", format!("{from}, {{{{brand}}}}"))
        .button("Review and sign", format!("{}/sign/{token}", app_url()))
        .after("This link is personal to you. Please don't forward it.")
        .note("Signing emails are part of the contract's record and can't be switched off.");
    let subject = format!("{}{from} sent you \"{title}\" to sign", if reminder { "Reminder: " } else { "" });
    mail::send(db, email, &subject, body, opts).await
}

/// requestOtp(): the one-time signing code.
pub async fn signing_code(db: &sqlx::PgPool, contract_id: &str, email: &str, title: &str, code: &str) -> Result<(), String> {
    let body = Email::new(format!("Your code is {code}")).kicker("Signing code")
        .p(format!("Use this one-time code to sign \"{title}\". It expires in 10 minutes."))
        .after("If you didn't request this, ignore this email.");
    mail::send(db, email, &format!("Your signing code: {code}"), body, hint(db, contract_id).await).await
}

/// declineContract(): tells the contract's creator.
pub async fn declined(db: &sqlx::PgPool, contract_id: &str, creator_id: &str, signer_name: &str, title: &str, reason: &str) {
    let Some(to) = crate::mail_alerts::email_of(db, creator_id).await else { return };
    let body = Email::new(format!("{signer_name} declined \"{title}\"")).kicker("Contract declined").fact("Reason", reason)
        .button("Open the contract", format!("{}/contracts/{contract_id}", app_url()));
    if let Err(e) = mail::send(db, &to, &format!("{signer_name} declined \"{title}\""), body, Opts::default()).await { eprintln!("[contract] decline email failed: {e}"); }
}

/// completeContract(): every signer gets a link to their sealed copy; the sender gets a note. Failures are logged.
pub async fn completed(db: &sqlx::PgPool, contract_id: &str) {
    let row: Option<(String, Option<String>, String)> = sqlx::query_as(
        r#"select c.title, c."finalPdfHash", u.email from "Contract" c join "User" u on u.id = c."createdById" where c.id = $1"#,
    ).bind(contract_id).fetch_optional(db).await.ok().flatten();
    let Some((title, hash, creator_email)) = row else { return };
    let hash = hash.unwrap_or_default();
    let signers: Vec<(String, String, String)> = sqlx::query_as(r#"select name, email, token from "Signer" where "contractId" = $1 order by "order""#)
        .bind(contract_id).fetch_all(db).await.unwrap_or_default();
    let app = app_url();
    for (name, email, token) in signers {
        let body = Email::new(format!("\"{title}\" is signed")).kicker("Contract completed").greeting(format!("Hi {},", first(&name)))
            .p(format!("All parties have signed \"{title}\". Your sealed copy is ready."))
            .fact("Document", title.clone()).fact("Fingerprint", format!("SHA-256 {}…", hash.chars().take(16).collect::<String>()))
            .button("Download your copy", format!("{app}/api/sign/{token}/pdf"))
            .after(format!("You can check it at any time at {app}/verify. Full fingerprint (SHA-256): {hash}"));
        if let Err(e) = mail::send(db, &email, &format!("Completed: \"{title}\""), body, hint(db, contract_id).await).await {
            eprintln!("[contract] completion email failed {email}: {e}");
        }
    }
    let body = Email::new(format!("\"{title}\" is fully signed")).kicker("Contract completed")
        .p("All parties have signed. The sealed PDF is ready to download.")
        .button("Open the contract", format!("{app}/contracts/{contract_id}"));
    if let Err(e) = mail::send(db, &creator_email, &format!("Completed: \"{title}\""), body, Opts::default()).await {
        eprintln!("[contract] completion email to the sender failed: {e}");
    }
}
