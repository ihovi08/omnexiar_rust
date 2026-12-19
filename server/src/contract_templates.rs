//! Contracts, part 2b: templates and the clause library (src/app/(app)/contracts/templates/page.tsx,
//! lib/actions/templates.ts). Owners create, edit, publish and delete templates and keep the clause library; nobody else
//! sees Templates. A child of `contracts`, so it shares its private helpers.
//! Not here yet: a template's logo and page template uploads (part 3, with the PDF tools); they show as they are.
use super::*;
use super::editor::{ensure_simple_template, files_view, files_of};
use crate::contract_text::{as_kind, CLAUSE_CATEGORIES, KINDS};

const STARTER_NAME: &str = "Untitled template";

fn owner(me: &Me) -> Result<(), ApiError> { owner_only(me, "manage templates") }

#[derive(sqlx::FromRow)]
struct Row {
    id: String, name: String, body: String, status: String, version: i32,
    #[sqlx(rename = "usedCount")] used: i32,
    #[sqlx(rename = "updatedAt")] updated_at: NaiveDateTime,
    #[sqlx(rename = "publishedById")] published_by: Option<String>,
    #[sqlx(rename = "updatedById")] updated_by: Option<String>,
    #[sqlx(rename = "createdById")] created_by: String,
    #[sqlx(rename = "isDefault")] is_default: bool,
    layout: Option<String>, kind: Option<String>,
    #[sqlx(rename = "brandLogoKey")] logo_key: Option<String>, #[sqlx(rename = "brandLogoName")] logo_name: Option<String>,
    #[sqlx(rename = "brandLetterheadKey")] letter_key: Option<String>, #[sqlx(rename = "brandLetterheadName")] letter_name: Option<String>,
}

/// GET /api/contract-templates: everything the Templates page shows. Not an owner: who to ask instead.
pub async fn page(State(state): State<Shared>, me: Me) -> ApiResult<Value> {
    let db = &state.db;
    if me.role != "ADMIN" {
        let admin: Option<String> = sqlx::query_scalar(r#"select name from "User" where role = 'ADMIN' and active order by "createdAt" limit 1"#).fetch_optional(db).await?;
        return Ok(Json(json!({ "noAccess": true, "admin": admin })));
    }
    ensure_simple_template(db, &me.id).await?;
    let rows: Vec<Row> = sqlx::query_as(r#"select id, name, body, status, version, "usedCount", "updatedAt", "publishedById", "updatedById", "createdById", "isDefault", layout, kind,
            "brandLogoKey", "brandLogoName", "brandLetterheadKey", "brandLetterheadName"
        from "ContractTemplate" where "deletedAt" is null order by "isDefault" desc, status desc, "updatedAt" desc"#).fetch_all(db).await?;
    let links: Vec<(String, String)> = sqlx::query_as(r#"select "templateId", "clauseId" from "TemplateClause" order by "order""#).fetch_all(db).await?;
    let names: HashMap<String, String> = sqlx::query_as::<_, (String, String)>(r#"select id, name from "User""#).fetch_all(db).await?.into_iter().collect();
    let name_of = |id: &Option<String>| id.as_ref().and_then(|i| names.get(i).cloned());
    let templates: Vec<Value> = rows.iter().map(|t| json!({
        "id": t.id, "name": t.name, "body": t.body, "status": t.status, "version": t.version, "usedCount": t.used,
        "updatedAt": fmt(t.updated_at, "%-d %b"), "publishedBy": name_of(&t.published_by), "updatedBy": name_of(&t.updated_by.clone().or(Some(t.created_by.clone()))),
        "clauseIds": links.iter().filter(|l| l.0 == t.id).map(|l| l.1.clone()).collect::<Vec<_>>(),
        "branding": files_view(&state.secret, &files_of(&t.logo_key, &t.logo_name, &t.letter_key, &t.letter_name)),
        "isDefault": t.is_default, "layout": if t.layout.as_deref() == Some("SIMPLE") { Some("SIMPLE") } else { None }, "kind": as_kind(t.kind.as_deref()),
    })).collect();
    let clauses: Vec<(String, String, String, String, i32)> = sqlx::query_as(r#"select id, title, category, body, version from "ContractClause" where "archivedAt" is null order by category, title"#).fetch_all(db).await?;
    // The Simple agreement preview shows the first trading name (as in Figma), else Omnexiar.
    let first: Option<String> = sqlx::query_scalar(r#"select id from "TradingName" where "archivedAt" is null order by (kind <> 'TRADING'), "createdAt" limit 1"#).fetch_optional(db).await?;
    let b = brand_by_id(db, first.as_deref()).await?;
    let preview = json!({
        "id": b.id, "name": if b.id.is_some() { b.name.clone() } else { "ROMBI PIXEL LTD.".into() }, "kind": b.kind,
        "logoVersion": b.logo_key.as_ref().map(|k| k.chars().take(8).collect::<String>()), "colors": b.colors, "legalFooter": b.legal_footer,
    });
    Ok(Json(json!({
        "noAccess": false, "templates": templates,
        "clauses": clauses.into_iter().map(|c| json!({ "id": c.0, "title": c.1, "category": c.2, "body": c.3, "version": c.4 })).collect::<Vec<_>>(),
        "previewBrand": preview, "categories": CLAUSE_CATEGORIES,
    })))
}

#[derive(sqlx::FromRow)]
struct Live { id: String, name: String, body: String, status: String, kind: Option<String> }
async fn live(db: &sqlx::PgPool, id: &str) -> Result<Live, ApiError> {
    sqlx::query_as(r#"select id, name, body, status, kind from "ContractTemplate" where id = $1 and "deletedAt" is null"#)
        .bind(id).fetch_optional(db).await?.ok_or_else(|| ApiError::not_found("Template not found"))
}

#[derive(Deserialize)]
pub struct SaveBody { id: Option<String>, name: String, body: String, kind: Option<String> }

/// saveTemplate. Editing a published template's text bumps its version and re-publishes it (owners only edit here).
/// The default type is a setting, not template text: it doesn't bump the version.
pub async fn save(State(state): State<Shared>, me: Me, Json(b): Json<SaveBody>) -> ApiResult<Value> {
    let db = &state.db;
    owner(&me)?;
    let name = b.name.trim().to_string();
    let body = b.body.trim().to_string();
    if name.chars().count() < 3 { return Err(ApiError::bad("Give the template a name")); }
    if name.chars().count() > 120 { return Err(ApiError::bad("Template names can be up to 120 characters")); }
    if body.chars().count() < 20 { return Err(ApiError::bad("Template text is too short")); }
    if body.chars().count() > 100_000 { return Err(ApiError::bad("Template text is too long")); }
    if let Some(k) = &b.kind { if !KINDS.contains(&k.as_str()) { return Err(ApiError::bad("Pick a contract type")); } }
    let now = util::now();
    let Some(id) = b.id else {
        let id = util::new_id();
        sqlx::query(r#"insert into "ContractTemplate" (id, name, body, kind, "createdById", "updatedById", "createdAt", "updatedAt") values ($1, $2, $3, $4, $5, $5, $6, $6)"#)
            .bind(&id).bind(&name).bind(&body).bind(&b.kind).bind(&me.id).bind(now).execute(db).await?;
        return Ok(Json(json!({ "id": id })));
    };
    let t = live(db, &id).await?;
    if b.kind.is_some() && b.kind != t.kind {
        sqlx::query(r#"update "ContractTemplate" set kind = $2, "updatedById" = $3, "updatedAt" = $4 where id = $1"#).bind(&t.id).bind(&b.kind).bind(&me.id).bind(now).execute(db).await?;
    }
    if t.name != name || t.body != body {
        let published = t.status == "PUBLISHED";
        sqlx::query(r#"update "ContractTemplate" set name = $2, body = $3, "updatedById" = $4, "updatedAt" = $5, version = version + $6,
                "publishedAt" = case when $7 then $5 else "publishedAt" end, "publishedById" = case when $7 then $4 else "publishedById" end where id = $1"#)
            .bind(&t.id).bind(&name).bind(&body).bind(&me.id).bind(now).bind(if published { 1 } else { 0 }).bind(published).execute(db).await?;
    }
    Ok(Json(json!({ "id": t.id })))
}

/// POST /api/contract-templates/new: "New template" starts from the Statement of Work starter.
pub async fn create(state: State<Shared>, me: Me) -> ApiResult<Value> {
    let starter = format!("# Statement of Work\n\nThis agreement is made between ROMBI PIXEL LTD. and {{{{client.name}}}} on {{{{today}}}}.\nProject: {{{{project.name}}}} · Start {{{{start_date}}}}\n\n## Schedule A — Deliverables\nDescribe what will be delivered.");
    save(state, me, Json(SaveBody { id: None, name: STARTER_NAME.into(), body: starter, kind: None })).await
}

pub async fn publish(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    owner_only(&me, "publish templates")?;
    let t = live(&state.db, &id).await?;
    sqlx::query(r#"update "ContractTemplate" set status = 'PUBLISHED', "publishedAt" = $2, "publishedById" = $3, "updatedAt" = $2 where id = $1"#)
        .bind(&t.id).bind(util::now()).bind(&me.id).execute(&state.db).await?;
    Ok(Json(json!({})))
}

pub async fn unpublish(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    owner_only(&me, "unpublish templates")?;
    let t = live(&state.db, &id).await?;
    sqlx::query(r#"update "ContractTemplate" set status = 'DRAFT', "updatedAt" = $2 where id = $1"#).bind(&t.id).bind(util::now()).execute(&state.db).await?;
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
pub struct DefaultBody { on: bool }

/// setDefaultTemplate: New contract starts from this one. At most one; published only.
pub async fn set_default(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<DefaultBody>) -> ApiResult<Value> {
    let db = &state.db;
    owner_only(&me, "choose the default template")?;
    let t = live(db, &id).await?;
    if b.on && t.status != "PUBLISHED" { return Err(ApiError::bad("Publish the template before making it the default.")); }
    let mut tx = db.begin().await?;
    if b.on { sqlx::query(r#"update "ContractTemplate" set "isDefault" = false where "isDefault" and id <> $1"#).bind(&t.id).execute(&mut *tx).await?; }
    sqlx::query(r#"update "ContractTemplate" set "isDefault" = $2 where id = $1"#).bind(&t.id).bind(b.on).execute(&mut *tx).await?;
    tx.commit().await?;
    audit(db, "SETTINGS_CHANGED", "SETTINGS", Some((&me.id, &me.name)), Some((&t.id, &format!("Default contract template: {}", t.name))),
        Some(if b.on { "now the default for new contracts" } else { "no longer the default" })).await;
    Ok(Json(json!({})))
}

pub async fn duplicate(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let db = &state.db;
    owner(&me)?;
    let t = live(db, &id).await?;
    let copy = util::new_id();
    let now = util::now();
    let name: String = format!("{} (copy)", t.name).chars().take(120).collect();
    let mut tx = db.begin().await?;
    sqlx::query(r#"insert into "ContractTemplate" (id, name, body, "createdById", "updatedById", "brandLogoKey", "brandLogoName", "brandLetterheadKey", "brandLetterheadName", layout, kind, "createdAt", "updatedAt")
            select $2, $3, body, $4, $4, "brandLogoKey", "brandLogoName", "brandLetterheadKey", "brandLetterheadName", layout, kind, $5, $5 from "ContractTemplate" where id = $1"#)
        .bind(&t.id).bind(&copy).bind(&name).bind(&me.id).bind(now).execute(&mut *tx).await?;
    sqlx::query(r#"insert into "TemplateClause" ("templateId", "clauseId", "order") select $2, "clauseId", "order" from "TemplateClause" where "templateId" = $1"#)
        .bind(&t.id).bind(&copy).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "id": copy })))
}

/// Soft delete, so the page can offer Undo.
pub async fn delete(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    owner(&me)?;
    let t = live(&state.db, &id).await?;
    sqlx::query(r#"update "ContractTemplate" set "deletedAt" = $2, "updatedById" = $3, "updatedAt" = $2 where id = $1"#)
        .bind(&t.id).bind(util::now()).bind(&me.id).execute(&state.db).await?;
    Ok(Json(json!({})))
}

pub async fn restore(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    owner(&me)?;
    let r = sqlx::query(r#"update "ContractTemplate" set "deletedAt" = null, "updatedAt" = $2 where id = $1 and "deletedAt" is not null"#).bind(&id).bind(util::now()).execute(&state.db).await?;
    if r.rows_affected() == 0 { return Err(ApiError::not_found("Template not found")); }
    Ok(Json(json!({})))
}

/// A clause going in or out changes a published template: new version, re-published by the owner.
async fn touch(db: &sqlx::PgPool, t: &Live, me: &Me) -> Result<(), ApiError> {
    let published = t.status == "PUBLISHED";
    sqlx::query(r#"update "ContractTemplate" set version = version + $2, "updatedById" = $3, "updatedAt" = $4,
            "publishedAt" = case when $5 then $4 else "publishedAt" end, "publishedById" = case when $5 then $3 else "publishedById" end where id = $1"#)
        .bind(&t.id).bind(if published { 1 } else { 0 }).bind(&me.id).bind(util::now()).bind(published).execute(db).await?;
    Ok(())
}

#[derive(Deserialize)]
pub struct ClauseRef { #[serde(rename = "clauseId")] clause_id: String }

pub async fn insert_clause(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<ClauseRef>) -> ApiResult<Value> {
    let db = &state.db;
    owner(&me)?;
    let clause: Option<String> = sqlx::query_scalar(r#"select id from "ContractClause" where id = $1 and "archivedAt" is null"#).bind(&b.clause_id).fetch_optional(db).await?;
    let Some(clause) = clause else { return Err(ApiError::not_found("Clause not found")) };
    let t = live(db, &id).await?;
    let (has, count): (bool, i64) = sqlx::query_as(r#"select bool_or("clauseId" = $2) is true, count(*) from "TemplateClause" where "templateId" = $1"#).bind(&t.id).bind(&clause).fetch_one(db).await?;
    if has { return Err(ApiError::bad("That clause is already in this template.")); }
    if count >= 40 { return Err(ApiError::bad("A template can hold up to 40 clauses.")); }
    sqlx::query(r#"insert into "TemplateClause" ("templateId", "clauseId", "order") values ($1, $2, $3)"#).bind(&t.id).bind(&clause).bind(count as i32).execute(db).await?;
    touch(db, &t, &me).await?;
    Ok(Json(json!({})))
}

pub async fn remove_clause(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<ClauseRef>) -> ApiResult<Value> {
    let db = &state.db;
    owner(&me)?;
    let t = live(db, &id).await?;
    let r = sqlx::query(r#"delete from "TemplateClause" where "templateId" = $1 and "clauseId" = $2"#).bind(&t.id).bind(&b.clause_id).execute(db).await?;
    if r.rows_affected() > 0 { touch(db, &t, &me).await?; }
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
pub struct ClauseBody { id: Option<String>, title: String, category: String, body: String }

/// saveClause: the legal-approved library. Editing a clause bumps its version.
pub async fn save_clause(State(state): State<Shared>, me: Me, Json(b): Json<ClauseBody>) -> ApiResult<Value> {
    let db = &state.db;
    owner_only(&me, "change the clause library")?;
    let title = b.title.trim().to_string();
    let body = b.body.trim().to_string();
    if title.chars().count() < 3 { return Err(ApiError::bad("Give the clause a title")); }
    if title.chars().count() > 120 { return Err(ApiError::bad("Clause titles can be up to 120 characters")); }
    if !CLAUSE_CATEGORIES.contains(&b.category.as_str()) { return Err(ApiError::bad("Pick a category")); }
    if body.chars().count() < 10 { return Err(ApiError::bad("Clause text is too short")); }
    if body.chars().count() > 10_000 { return Err(ApiError::bad("Clause text is too long")); }
    let now = util::now();
    match b.id {
        Some(id) => {
            let r = sqlx::query(r#"update "ContractClause" set title = $2, category = $3, body = $4, version = version + 1, "updatedAt" = $5 where id = $1 and "archivedAt" is null"#)
                .bind(&id).bind(&title).bind(&b.category).bind(&body).bind(now).execute(db).await?;
            if r.rows_affected() == 0 { return Err(ApiError::not_found("Clause not found")); }
            Ok(Json(json!({ "id": id })))
        }
        None => {
            let id = util::new_id();
            sqlx::query(r#"insert into "ContractClause" (id, title, category, body, "createdById", "createdAt", "updatedAt") values ($1, $2, $3, $4, $5, $6, $6)"#)
                .bind(&id).bind(&title).bind(&b.category).bind(&body).bind(&me.id).bind(now).execute(db).await?;
            Ok(Json(json!({ "id": id })))
        }
    }
}

pub async fn archive_clause(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    owner_only(&me, "change the clause library")?;
    sqlx::query(r#"update "ContractClause" set "archivedAt" = $2, "updatedAt" = $2 where id = $1 and "archivedAt" is null"#).bind(&id).bind(util::now()).execute(&state.db).await?;
    Ok(Json(json!({})))
}
