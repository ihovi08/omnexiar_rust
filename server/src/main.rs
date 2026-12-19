//! Omnexiar server in Rust. Reads and writes the same Postgres tables as the Prisma app, serves the
//! Leptos web build, and answers the JSON API under /api.
#![recursion_limit = "512"]
mod approvals;
mod auth;
mod leave;
mod automations;
mod boards;
mod contract_doc;
mod contract_text;
mod contracts;
mod finance;
mod finance_math;
mod planning;
mod overview;
mod pdf_metrics;
mod pdf_writer;
mod seal;
mod signature_clean;
mod notes;
mod notes_inline;
mod people;
mod quickadd;
mod reports;
mod settings;
mod shared;
mod sheet;
mod tasks;
mod team;
mod timeoff;
mod times;
mod util;

use axum::{
    extract::Request,
    http::{header, Method, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde_json::json;
use sqlx::postgres::PgPoolOptions;
use std::{net::SocketAddr, sync::Arc};
use tower_http::services::{ServeDir, ServeFile};

pub struct AppState {
    pub db: sqlx::PgPool,
    pub secret: Vec<u8>,
    pub secure_cookie: bool,
    pub logins: auth::LoginGuard,
}
pub type Shared = Arc<AppState>;

/// Every API error is `{ "error": "<message people can read>" }` with a matching status.
pub struct ApiError(pub StatusCode, pub String);
impl ApiError {
    pub fn bad(msg: impl Into<String>) -> Self { Self(StatusCode::BAD_REQUEST, msg.into()) }
    pub fn not_found(msg: impl Into<String>) -> Self { Self(StatusCode::NOT_FOUND, msg.into()) }
    pub fn forbidden(msg: impl Into<String>) -> Self { Self(StatusCode::FORBIDDEN, msg.into()) }
}
impl IntoResponse for ApiError {
    fn into_response(self) -> Response { (self.0, Json(json!({ "error": self.1 }))).into_response() }
}
impl From<sqlx::Error> for ApiError {
    fn from(e: sqlx::Error) -> Self {
        eprintln!("database error: {e}");
        Self(StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong. Please try again.".into())
    }
}
pub type ApiResult<T> = Result<Json<T>, ApiError>;

#[tokio::main]
async fn main() {
    let url = std::env::var("DATABASE_URL").expect("DATABASE_URL is required");
    let secret = std::env::var("SESSION_SECRET").expect("SESSION_SECRET is required (32+ random characters)");
    assert!(secret.len() >= 32, "SESSION_SECRET must be at least 32 characters");
    let db = PgPoolOptions::new().max_connections(10).connect(&url).await.expect("can't connect to Postgres");
    let state: Shared = Arc::new(AppState {
        db,
        secret: secret.into_bytes(),
        secure_cookie: std::env::var("COOKIE_SECURE").map(|v| v == "1").unwrap_or(false),
        logins: auth::LoginGuard::default(),
    });

    let api = Router::new()
        .route("/health", get(|| async { Json(json!({ "ok": true })) }))
        .route("/auth/login", post(auth::login))
        .route("/auth/logout", post(auth::logout))
        .route("/me", get(auth::me))
        .route("/overview", get(overview::overview))
        .route("/people", get(people::people))
        .route("/people/{id}/role", post(people::set_role))
        .route("/people/{id}/manager", post(people::set_manager))
        .route("/people/{id}/title", post(people::set_title))
        .route("/people/{id}/active", post(people::set_active))
        .route("/people/{id}/reset-mfa", post(people::reset_mfa))
        .route("/invites", post(people::create_invites))
        .route("/invites/{id}/resend", post(people::resend_invite))
        .route("/invites/{id}/revoke", post(people::revoke_invite))
        .route("/notes/sidebar", get(notes::sidebar))
        .route("/notes/home", get(notes::home))
        .route("/notes/trash", get(notes::trash))
        .route("/notes/updates", get(notes::updates))
        .route("/notes/updates/seen", post(notes::updates_seen))
        .route("/notes/search", get(notes::search))
        .route("/notes/people", get(notes::candidates))
        .route("/notes/import", post(notes::import))
        .route("/notes/pages", post(notes::create_page))
        .route("/notes/pages/{id}", get(notes::page))
        .route("/notes/pages/{id}/move", post(notes::move_page))
        .route("/notes/pages/{id}/move-targets", get(notes::move_targets))
        .route("/notes/pages/{id}/duplicate", post(notes::duplicate_page))
        .route("/notes/pages/{id}/trash", post(notes::trash_page))
        .route("/notes/pages/{id}/restore", post(notes::restore_page))
        .route("/notes/pages/{id}/delete", post(notes::delete_forever))
        .route("/notes/pages/{id}/favorite", post(notes::favorite_page))
        .route("/notes/pages/{id}/content", get(notes::edit::content))
        .route("/notes/pages/{id}/save", post(notes::edit::save))
        .route("/notes/pages/{id}/props", post(notes::edit::props))
        .route("/notes/pages/{id}/link-task", post(notes::edit::link_task))
        .route("/notes/pages/{id}/versions", get(notes::edit::versions))
        .route("/notes/pages/{id}/versions/{vid}/restore", post(notes::edit::restore_version))
        .route("/notes/pages/{id}/comments", get(notes::edit::comments).post(notes::edit::add_comment))
        .route("/notes/comments/{id}/resolve", post(notes::edit::resolve_comment))
        .route("/notes/pages/{id}/access", post(notes::edit::page_access))
        .route("/notes/pages/{id}/member", post(notes::edit::page_member))
        .route("/notes/pages/{id}/client-shared", post(notes::edit::page_client_shared))
        .route("/notes/picker", get(notes::edit::picker))
        .route("/notes/embeds", post(notes::edit::embeds))
        .route("/notes/spaces", post(notes::create_space))
        .route("/notes/spaces/{id}", get(notes::space).post(notes::update_space))
        .route("/notes/spaces/{id}/favorite", post(notes::favorite_space))
        .route("/notes/spaces/{id}/member", post(notes::space_member))
        .route("/notes/spaces/{id}/client-shared", post(notes::space_client_shared))
        .route("/notes/spaces/{id}/client-access", post(notes::space_client_access))
        .route("/contracts", get(contracts::list))
        .route("/contracts/{id}", get(contracts::detail))
        .route("/contracts/{id}/send", post(contracts::send))
        .route("/contracts/{id}/remind", post(contracts::remind))
        .route("/contracts/{id}/void", post(contracts::void))
        .route("/contracts/{id}/delete", post(contracts::delete))
        .route("/contracts/{id}/duplicate", post(contracts::duplicate))
        .route("/contracts/{id}/move", post(contracts::move_contract))
        .route("/contracts/{id}/finalize", post(contracts::sealing::finalize))
        .route("/contracts/{id}/pdf", get(contracts::sealing::download))
        .route("/contracts/{id}/preview", get(contracts::sealing::preview))
        .route("/sign/{token}/pdf", get(contracts::sealing::signer_download))
        .route("/sign/{token}", get(contracts::signing::page))
        .route("/sign/{token}/view", post(contracts::signing::view))
        .route("/sign/{token}/otp", post(contracts::signing::request_otp))
        .route("/sign/{token}/otp/verify", post(contracts::signing::verify_otp))
        .route("/sign/{token}/preview", get(contracts::signing::preview_pdf).post(contracts::signing::preview))
        .route("/sign/{token}/sign", post(contracts::signing::sign))
        .route("/sign/{token}/decline", post(contracts::signing::decline))
        .route("/verify", post(contracts::sealing::verify).layer(axum::extract::DefaultBodyLimit::max(20 * 1024 * 1024 + 64 * 1024)))
        .route("/verify/seal", get(contracts::sealing::seal_info))
        .route("/contracts/editor", get(contracts::editor::new_data))
        .route("/contracts/{id}/editor", get(contracts::editor::edit_data))
        .route("/contracts/save", post(contracts::editor::save))
        .route("/contracts/client-hint", post(contracts::editor::client_hint))
        .route("/contracts/{id}/change-request", post(contracts::editor::change_request))
        .route("/contract-clients", post(contracts::editor::create_client))
        .route("/contract-templates", get(contracts::templates::page))
        .route("/contract-templates/new", post(contracts::templates::create))
        .route("/contract-templates/save", post(contracts::templates::save))
        .route("/contract-templates/{id}/publish", post(contracts::templates::publish))
        .route("/contract-templates/{id}/unpublish", post(contracts::templates::unpublish))
        .route("/contract-templates/{id}/default", post(contracts::templates::set_default))
        .route("/contract-templates/{id}/duplicate", post(contracts::templates::duplicate))
        .route("/contract-templates/{id}/delete", post(contracts::templates::delete))
        .route("/contract-templates/{id}/restore", post(contracts::templates::restore))
        .route("/contract-templates/{id}/branding", post(contracts::branding::set_template))
        .route("/contracts/branding", post(contracts::branding::upload).layer(axum::extract::DefaultBodyLimit::max(5 * 1024 * 1024 + 64 * 1024)))
        .route("/contracts/branding/file", get(contracts::branding::file))
        .route("/contracts/branding/preview", get(contracts::branding::preview))
        .route("/settings/contract-branding", get(contracts::branding::workspace).post(contracts::branding::set_workspace))
        .route("/brand/{id}/logo", get(contracts::branding::trading_logo))
        .route("/finance", get(finance::page))
        .route("/finance/invoices/{id}", get(finance::editor))
        .route("/invoices", post(finance::actions::create))
        .route("/invoices/export", get(finance::pdf::export))
        .route("/invoices/{id}", post(finance::actions::save))
        .route("/invoices/{id}/pdf", get(finance::pdf::invoice))
        .route("/invoices/{id}/hours", post(finance::actions::add_hours))
        .route("/invoices/{id}/sent", post(finance::actions::mark_sent))
        .route("/invoices/{id}/reminders", post(finance::actions::reminders))
        .route("/invoices/{id}/payments", post(finance::actions::record_payment))
        .route("/invoices/{id}/paid", post(finance::actions::mark_paid))
        .route("/invoices/{id}/unpaid", post(finance::actions::undo_paid))
        .route("/invoices/{id}/void", post(finance::actions::void))
        .route("/invoices/{id}/credit", post(finance::actions::credit))
        .route("/invoices/{id}/discard", post(finance::actions::discard))
        .route("/invoices/{id}/duplicate", post(finance::actions::duplicate))
        .route("/invoice-payments/{id}/delete", post(finance::actions::remove_payment))
        .route("/credit-notes/{id}/pdf", get(finance::pdf::credit_note))
        .route("/contract-templates/{id}/clauses/insert", post(contracts::templates::insert_clause))
        .route("/contract-templates/{id}/clauses/remove", post(contracts::templates::remove_clause))
        .route("/contract-clauses/save", post(contracts::templates::save_clause))
        .route("/contract-clauses/{id}/archive", post(contracts::templates::archive_clause))
        .route("/contract-bulk", get(contracts::bulk::page).post(contracts::bulk::send))
        .route("/contract-folders", post(contracts::create_folder))
        .route("/contract-folders/{id}", post(contracts::rename_folder))
        .route("/contract-folders/{id}/delete", post(contracts::delete_folder))
        .route("/projects", get(boards::list_projects).post(boards::create_project))
        .route("/boards/{id}", get(boards::board_page))
        .route("/boards/{id}/boards", post(boards::create_board))
        .route("/boards/{id}/columns", post(boards::create_column))
        .route("/columns/{id}/tasks", post(boards::create_task))
        .route("/columns/{id}", post(boards::rename_column))
        .route("/columns/{id}/delete", post(boards::delete_column))
        .route("/tasks/{id}/move", post(boards::move_task))
        .route("/tasks/{id}", get(tasks::detail).post(tasks::update))
        .route("/tasks/{id}/fields/{field}", post(tasks::set_field))
        .route("/tasks/{id}/checklist", post(tasks::add_check))
        .route("/checklist/{id}", post(tasks::toggle_check))
        .route("/checklist/{id}/delete", post(tasks::delete_check))
        .route("/tasks/{id}/archive", post(tasks::archive))
        .route("/tasks/{id}/unarchive", post(tasks::unarchive))
        .route("/tasks/{id}/delete", post(tasks::delete))
        .route("/boards/{id}/trash", get(tasks::trash_list))
        .route("/trash/{id}/restore", post(tasks::restore))
        .route("/tasks/{id}/comments", post(tasks::add_comment))
        .route("/comments/{id}/resolve", post(tasks::resolve_comment))
        .route("/comments/{id}/react", post(tasks::react))
        .route("/tasks/{id}/timer/start", post(tasks::start_timer))
        .route("/timer/stop", post(tasks::stop_timer))
        // Times
        .route("/times/tabs", get(times::tabs))
        .route("/times/track", get(times::track))
        .route("/times/calendar", get(times::calendar))
        .route("/time/log", post(times::log_entry))
        .route("/time/entries/{id}", post(times::update_entry))
        .route("/time/bulk", post(times::bulk))
        .route("/times/sheet", get(sheet::sheet))
        .route("/times/approvals", get(approvals::approvals))
        .route("/times/team", get(team::team))
        .route("/times/planning", get(planning::planning))
        .route("/time/book", post(planning::book))
        .route("/times/reports", get(reports::report))
        .route("/times/reports/saved", post(reports::save))
        .route("/times/reports/saved/{id}/delete", post(reports::delete))
        .route("/times/reports/saved/{id}/share", post(reports::share))
        .route("/reports/export", get(reports::export))
        .route("/times/timeoff", get(timeoff::view))
        .route("/time/off", post(timeoff::request))
        .route("/time/off/{id}/review", post(timeoff::review))
        .route("/time/off/{id}/cancel", post(timeoff::cancel))
        .route("/time/review", post(approvals::review))
        .route("/time/manual", post(sheet::add_manual))
        .route("/time/entries/{id}/delete", post(sheet::delete_entry))
        .route("/time/entries/{id}/billable", post(sheet::set_billable))
        .route("/time/day-total", post(sheet::day_total))
        .route("/time/copy-last-week", post(sheet::copy_last_week))
        .route("/time/submit", post(sheet::submit))
        .route("/timesheets/{id}/reopen", post(sheet::reopen))
        .route("/timesheet/export", get(sheet::export))
        // Project settings
        .route("/boards/{id}/settings", get(settings::overview))
        .route("/boards/{id}/details", post(settings::update_details))
        .route("/boards/{id}/milestones", post(settings::add_milestone))
        .route("/milestones/{id}/delete", post(settings::delete_milestone))
        .route("/boards/{id}/members", get(settings::members).post(settings::add_member))
        .route("/boards/{id}/members/{user}", post(settings::set_member_role))
        .route("/boards/{id}/members/{user}/delete", post(settings::remove_member))
        .route("/boards/{id}/open", post(settings::open_to_everyone))
        .route("/boards/{id}/fields", post(settings::save_field))
        .route("/fields/{id}/delete", post(settings::delete_field))
        .route("/boards/{id}/project-trash", get(settings::project_trash))
        .route("/boards/{id}/archive", post(settings::set_archived))
        .route("/boards/{id}/delete", post(settings::delete_board))
        .route("/boards/{id}/template", post(settings::save_as_template))
        .route("/boards/{id}/export", get(settings::export_csv))
        .route("/boards/{id}/automations", get(settings::automations_page).post(settings::save_automation))
        .route("/boards/{id}/automations/test", post(settings::test_automation))
        .route("/automations/{id}/enabled", post(settings::set_automation_enabled))
        .route("/automations/{id}/delete", post(settings::delete_automation))
        .fallback(|| async { ApiError::not_found("Not found") });

    let dist = std::env::var("WEB_DIST").unwrap_or_else(|_| "web/dist".into());
    let web = ServeDir::new(&dist).fallback(ServeFile::new(format!("{dist}/index.html")));
    let app = Router::new()
        .nest("/api", api)
        .fallback_service(web)
        .layer(middleware::from_fn(same_origin))
        .with_state(state);

    let port: u16 = std::env::var("PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(4100);
    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    println!("omnexiar-server on http://localhost:{port} (web from {dist})");
    let listener = tokio::net::TcpListener::bind(addr).await.unwrap();
    axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await.unwrap();
}

/// Writes must come from this site: a POST whose Origin isn't this host is refused (CSRF guard on top of SameSite=Lax).
async fn same_origin(req: Request, next: Next) -> Response {
    if req.method() != Method::GET && req.method() != Method::HEAD {
        let host = req.headers().get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or("");
        let origin = req.headers().get(header::ORIGIN).and_then(|h| h.to_str().ok());
        let ok = match origin {
            Some(o) => o.split("://").nth(1).map(|h| h == host).unwrap_or(false),
            None => false,
        };
        if !ok {
            return ApiError::forbidden("This request didn't come from Omnexiar.").into_response();
        }
    }
    next.run(req).await
}
