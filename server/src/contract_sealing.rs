//! After the last signature: completeContract() and finalizeContract() (lib/actions/contracts.ts), the PDF
//! downloads (api/contracts/[id]/pdf, api/contracts/[id]/preview, api/sign/[token]/pdf) and Verify
//! (api/verify/route.ts, app/verify/page.tsx).
//! Not in the Rust build yet: what the Next app does after sealing (afterSealed: portal invites, the client's billing
//! rate and billing email, the project budget, subcontractor setup) and the completion emails. Signers who are
//! workspace users get an inbox notification.
use super::pdf::{pdf_response, render, SealInfo};
use super::*;
use axum::body::Bytes;
use axum::response::{IntoResponse, Response};

/// verifyChain(): the head hash, or the first broken link.
pub(crate) async fn chain_head(db: &sqlx::PgPool, contract_id: &str) -> Result<Result<String, i32>, ApiError> {
    let events: Vec<E> = sqlx::query_as(r#"select id, seq, action, actor, detail, ip, "userAgent", "createdAt", "prevHash", hash from "AuditEvent" where "contractId" = $1 order by seq"#)
        .bind(contract_id).fetch_all(db).await?;
    let mut prev = GENESIS.to_string();
    for e in &events {
        if e.prev_hash != prev || event_hash(&e.prev_hash, contract_id, e.seq, &e.action, &e.actor, e.detail.as_deref(), e.ip.as_deref(), e.user_agent.as_deref(), e.created_at) != e.hash {
            return Ok(Err(e.seq));
        }
        prev = e.hash.clone();
    }
    Ok(Ok(prev))
}

/// completeContract(): the final PDF with its certificate of completion, sealed with the platform certificate.
/// Idempotent: the contract only becomes COMPLETED together with its sealed PDF, so a failure leaves it SENT
/// (everyone signed) and an owner can retry with "Finalize & seal PDF".
pub(crate) async fn complete(db: &sqlx::PgPool, id: &str, m: &Meta) -> Result<(), ApiError> {
    let sealed: Option<bool> = sqlx::query_scalar(r#"select "finalPdf" is not null from "Contract" where id = $1"#).bind(id).fetch_optional(db).await?;
    if sealed.ok_or_else(|| ApiError::not_found("Not found"))? { return Ok(()); }
    let done: Option<NaiveDateTime> = sqlx::query_scalar(r#"select "createdAt" from "AuditEvent" where "contractId" = $1 and action = 'COMPLETED' order by seq limit 1"#).bind(id).fetch_optional(db).await?;
    let completed_at = match done {
        Some(t) => t,
        None => { append_event(db, id, "COMPLETED", "system", Some("all parties signed"), m).await?; util::now() }
    };
    let completed_at: NaiveDateTime = sqlx::query_scalar(r#"select "createdAt" from "AuditEvent" where "contractId" = $1 and action = 'COMPLETED' order by seq limit 1"#)
        .bind(id).fetch_optional(db).await?.unwrap_or(completed_at);
    let head = chain_head(db, id).await?.map_err(|seq| ApiError(axum::http::StatusCode::INTERNAL_SERVER_ERROR, format!("Audit chain broken at event {seq}")))?;
    let fingerprint = crate::seal::get().map_err(seal_error)?.fingerprint.clone();
    let r = render(db, id, Some(completed_at), SealInfo { verify_url: format!("{}/verify", util::app_url()), fingerprint, chain_head: head }, None).await?;
    let reason = format!("Executed contract {id}");
    let (pdf, fp) = tokio::task::spawn_blocking(move || crate::seal::seal_pdf(r.doc, r.pages[0], &reason))
        .await.map_err(|e| seal_error(e.to_string()))?.map_err(seal_error)?;
    let hash = doc::sha256_hex(&pdf);
    let updated = sqlx::query(r#"update "Contract" set status = 'COMPLETED', "completedAt" = $2, "finalPdf" = $3, "finalPdfHash" = $4, "sealCertFingerprint" = $5 where id = $1 and "finalPdf" is null"#)
        .bind(id).bind(completed_at).bind(&pdf).bind(&hash).bind(&fp).execute(db).await?;
    if updated.rows_affected() != 1 { return Ok(()); }
    append_event(db, id, "SEALED", "system", Some(&format!("final PDF sha256 {hash}; PAdES seal cert sha256 {fp}")), m).await?;

    crate::mail_contracts::completed(db, id).await;
    let (title, creator): (String, String) = sqlx::query_as(r#"select title, "createdById" from "Contract" where id = $1"#).bind(id).fetch_one(db).await?;
    let users: Vec<Option<String>> = sqlx::query_scalar(r#"select "userId" from "Signer" where "contractId" = $1"#).bind(id).fetch_all(db).await?;
    let mut ids = vec![Some(creator)];
    ids.extend(users);
    if let Err(e) = notify(db, &ids, Notify { kind: "COMPLETED", title: format!("“{title}” is fully signed"), body: Some("The sealed PDF is ready to download.".into()), href: format!("/contracts/{id}"), actor_name: None }, None).await {
        eprintln!("[contract] completion notice failed: {}", e.1);
    }
    Ok(())
}

fn seal_error(e: impl std::fmt::Display) -> ApiError {
    eprintln!("[contract] sealing failed: {e}");
    ApiError(axum::http::StatusCode::INTERNAL_SERVER_ERROR, "Sealing the PDF failed. Try “Finalize & seal PDF” again in a minute.".into())
}

/// "Finalize & seal PDF": an owner's retry when sealing failed after everyone signed.
pub async fn finalize(State(state): State<Shared>, me: Me, headers: HeaderMap, Path(id): Path<String>) -> ApiResult<Value> {
    let db = &state.db;
    let c = load(db, &id).await?;
    if c.created_by_id != me.id && me.role != "ADMIN" { return Err(ApiError::not_found("Not found")); }
    if c.has_pdf { return Ok(Json(json!({ "ok": "PDF sealed" }))); }
    let signers = signers_of(db, &id).await?;
    if signers.is_empty() || !signers.iter().all(|s| s.status == "SIGNED") { return Err(ApiError::bad("Not everyone has signed yet")); }
    complete(db, &id, &meta(&headers)).await?;
    Ok(Json(json!({ "ok": "PDF sealed" })))
}

async fn can_see(db: &sqlx::PgPool, me: &Me, id: &str) -> Result<bool, ApiError> {
    let r: Option<(String, bool)> = sqlx::query_as(r#"select "createdById", exists (select 1 from "Signer" s where s."contractId" = c.id and s."userId" = $2) from "Contract" c where id = $1"#)
        .bind(id).bind(&me.id).fetch_optional(db).await?;
    Ok(r.is_some_and(|(by, signer)| by == me.id || me.privileged() || signer))
}

/// The sealed PDF, for its creator, owners and managers, and its signers.
pub async fn download(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> Result<Response, ApiError> {
    let db = &state.db;
    if !can_see(db, &me, &id).await? { return Err(ApiError::not_found("Not found")); }
    let r: Option<(String, Option<Vec<u8>>)> = sqlx::query_as(r#"select title, "finalPdf" from "Contract" where id = $1"#).bind(&id).fetch_optional(db).await?;
    match r { Some((title, Some(pdf))) => Ok(pdf_response(pdf, &title, &id, "signed", false)), _ => Err(ApiError::not_found("Not found")) }
}

/// A signer's copy from the link in their completion notice (no sign-in: the link is personal).
pub async fn signer_download(State(state): State<Shared>, Path(token): Path<String>) -> Result<Response, ApiError> {
    let r: Option<(String, String, Option<Vec<u8>>)> = sqlx::query_as(r#"select c.id, c.title, c."finalPdf" from "Signer" s join "Contract" c on c.id = s."contractId" where s.token = $1"#)
        .bind(&token).fetch_optional(&state.db).await?;
    match r { Some((id, title, Some(pdf))) => Ok(pdf_response(pdf, &title, &id, "signed", false)), _ => Err(ApiError::not_found("Not available")) }
}

/// "Preview PDF" on a draft: the same renderer, data and branding as the sealed PDF, before anyone signs. Shown
/// inline, never stored; unfilled {{placeholders}} stay as they are so they're easy to spot.
pub async fn preview(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> Result<Response, ApiError> {
    let db = &state.db;
    if !can_see(db, &me, &id).await? { return Err(ApiError::not_found("Not found")); }
    if util::hit(&format!("contract-preview:{}", me.id), 60, 600).is_err() {
        return Err(ApiError(axum::http::StatusCode::TOO_MANY_REQUESTS, "Too many previews — try again in a few minutes".into()));
    }
    let title: String = sqlx::query_scalar(r#"select title from "Contract" where id = $1"#).bind(&id).fetch_one(db).await?;
    let r = render(db, &id, None, SealInfo::default(), None).await?;
    let mut doc = r.doc;
    let mut out = vec![];
    doc.save_to(&mut out).map_err(|e| {
        eprintln!("[contract-preview] {id}: {e}");
        ApiError(axum::http::StatusCode::INTERNAL_SERVER_ERROR, "Couldn't build the preview. Check the contract text and branding, then try again.".into())
    })?;
    Ok(pdf_response(out, &title, &id, "preview", true))
}

// ───────────── Verify ─────────────

const MAX: usize = 20 * 1024 * 1024;

fn mask_email(e: &str) -> String {
    let Some(at) = e.rfind('@') else { return e.to_string() };
    let (local, domain) = (&e[..at], &e[at..]);
    let mut chars = local.chars();
    match chars.next() { Some(first) if at > 0 => format!("{first}{}{domain}", "•".repeat(chars.count().min(6))), _ => e.to_string() }
}

/// The seal certificate shown on /verify (null when this deployment can't read it).
pub async fn seal_info() -> Json<Value> {
    Json(match crate::seal::get() {
        Ok(s) => json!({ "subject": s.subject, "fingerprint": s.fingerprint, "selfSigned": s.self_signed }),
        Err(_) => Value::Null,
    })
}

/// Public: checks an uploaded PDF's embedded seal and matches its fingerprint against the sealed contracts.
/// The file is read in memory and not stored. The body is the PDF itself (Content-Type: application/pdf).
pub async fn verify(State(state): State<Shared>, headers: HeaderMap, body: Bytes) -> Result<Response, ApiError> {
    let ip = headers.get("x-real-ip").and_then(|v| v.to_str().ok()).unwrap_or("unknown").to_string();
    if let Err(wait) = util::hit(&format!("verify:{ip}"), 20, 600) {
        let mut r = ApiError(axum::http::StatusCode::TOO_MANY_REQUESTS, "Too many checks. Please wait a few minutes.".into()).into_response();
        r.headers_mut().insert("Retry-After", wait.to_string().parse().unwrap());
        return Ok(r);
    }
    if body.len() > MAX { return Err(ApiError(axum::http::StatusCode::PAYLOAD_TOO_LARGE, "File too large (max 20 MB)".into())); }
    if body.is_empty() { return Err(ApiError::bad("Upload a PDF file")); }
    if !body.starts_with(b"%PDF-") { return Err(ApiError::bad("That isn't a PDF file")); }
    let db = &state.db;
    let hash = doc::sha256_hex(&body);
    let bytes = body.to_vec();
    let sig = tokio::task::spawn_blocking(move || crate::seal::verify(&bytes)).await.map_err(|_| ApiError::bad("Couldn't read that file"))?;
    let mut known: Vec<String> = crate::seal::get().map(|s| vec![s.fingerprint.clone()]).unwrap_or_default();
    let found: Option<(String, String, String, Option<String>, Option<NaiveDateTime>, Option<String>)> = sqlx::query_as(
        r#"select id, title, status, "documentHash", "completedAt", "sealCertFingerprint" from "Contract" where "finalPdfHash" = $1 limit 1"#,
    ).bind(&hash).fetch_optional(db).await?;
    if let Some(fp) = found.as_ref().and_then(|f| f.5.clone()) { known.push(fp); }
    let issued_by_us = sig.cert_fingerprint.as_ref().is_some_and(|f| known.contains(f));
    let record = match &found {
        Some((id, title, status, dh, completed, _)) => {
            let signers: Vec<(String, String, Option<NaiveDateTime>, Option<String>)> = sqlx::query_as(r#"select name, email, "signedAt", "authMethod" from "Signer" where "contractId" = $1 order by "order""#)
                .bind(id).fetch_all(db).await?;
            let intact = chain_head(db, id).await?.is_ok();
            let t = |d: &Option<NaiveDateTime>| d.map(|d| fmt(d, "%-d %b %Y %H:%M"));
            Some(json!({
                "envelopeId": id, "title": title, "status": status, "documentHash": dh, "completedAt": t(completed), "auditChainIntact": intact,
                "signers": signers.iter().map(|s| json!({ "name": s.0, "email": mask_email(&s.1), "signedAt": t(&s.2), "authMethod": s.3 })).collect::<Vec<_>>(),
            }))
        }
        None => None,
    };
    let verdict = if sig.has_signature && !sig.covers_whole_file { "TAMPERED" }
        else if record.is_some() && sig.integrity && sig.signature_valid && issued_by_us { "VALID" }
        else if sig.has_signature && sig.integrity && sig.signature_valid && issued_by_us { "VALID_SEAL_UNKNOWN_RECORD" }
        else if sig.has_signature && (!sig.integrity || !sig.signature_valid) { "TAMPERED" }
        else { "UNKNOWN" };
    let mut signature = serde_json::to_value(&sig).unwrap();
    signature["issuedByUs"] = json!(issued_by_us);
    // Shown on the page as "Sealed at …" in the server's time, like the other dates.
    signature["signingTimeLabel"] = json!(sig.signing_time.as_deref().and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok()).map(|d| fmt(d.naive_utc(), "%-d %b %Y %H:%M:%S")));
    Ok(Json(json!({ "verdict": verdict, "sha256": hash, "signature": signature, "record": record })).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn masks() {
        assert_eq!(mask_email("finance@client-a.com"), "f••••••@client-a.com");
        assert_eq!(mask_email("ab@x.io"), "a•@x.io");
        assert_eq!(mask_email("a@x.io"), "a@x.io");
    }
}
