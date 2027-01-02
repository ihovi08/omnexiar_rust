//! Omnexiar server in Rust. Reads and writes the same Postgres tables as the Prisma app, serves the
//! Leptos web build, and answers the JSON API under /api.
#![recursion_limit = "512"]
mod approvals;
mod auth;
mod leave;
mod mfa;
mod automations;
mod boards;
mod chat;
mod chat_files;
mod chat_refs;
mod contract_doc;
mod contract_text;
mod contracts;
mod finance;
mod finance_math;
// Finance → Profit and Budgets.
mod finance_profit;
mod finance_budgets;
mod finance_staff;
mod finance_payroll;
mod finance_bills;
mod finance_expenses;
mod planning;
mod overview;
mod pdf_metrics;
mod pdf_writer;
mod seal;
mod signature_clean;
mod notes;
mod notes_inline;
mod people;
mod clients;
mod subk;
mod portal;
mod portfolio;
mod comment_files;
mod quickadd;
mod reports;
mod settings;
mod settings_account;
mod settings_mfa;
mod settings_money;
mod settings_workspace;
mod shared;
mod sheet;
mod tasks;
mod team;
mod timeoff;
mod times;
mod util;
// === live ===
mod live_api;
mod live_hub;
// === access ===
mod access_account;
mod access_register;
mod access_sso;
// === pages ===
mod pages_finances;
mod pages_help;
mod pages_import;
mod pages_misc;
mod pages_shared;
// === email ===
mod email_auto_invoices;
mod email_invoices;
mod email_jobs;
mod email_reset;
mod mail;
mod mail_alerts;
mod mail_contracts;
mod mail_notify;
mod mail_secrets;
// === mobile ===
mod mobile_shell;
// === times-mobile ===
mod times_mobile;
// === api ===
mod api_ai;
mod api_mcp;
mod api_secrets;
mod api_tools;
mod api_v1;
// === wise ===
mod wise_api;
mod wise_match;
mod wise_matching;
mod wise_payouts;
mod wise_secret;
// === avatars ===
mod avatars;
// === search ===
mod search_api;
// === e2ee ===
mod e2ee;
mod e2ee_chat;
mod migrations_extra;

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
    pub mfa: auth::MfaGuard,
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
    let db = PgPoolOptions::new().max_connections(20).connect(&url).await.expect("can't connect to Postgres");
    let state: Shared = Arc::new(AppState {
        db,
        secret: secret.into_bytes(),
        secure_cookie: std::env::var("COOKIE_SECURE").map(|v| v == "1").unwrap_or(false),
        logins: auth::LoginGuard::default(),
        mfa: auth::MfaGuard::default(),
    });

    let api = Router::new()
        .route("/health", get(|| async { Json(json!({ "ok": true })) }))
        .route("/auth/login", post(auth::login))
        .route("/auth/login/mfa", post(auth::login_mfa))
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
        // People → Clients (and the portal settings managers use)
        .route("/clients", get(clients::page))
        .route("/clients/save", post(clients::actions::save))
        .route("/clients/{id}/rate", post(clients::actions::save_rate))
        .route("/clients/{id}/trading", post(clients::actions::set_trading))
        .route("/clients/{id}/contacts", post(clients::actions::add_contacts))
        .route("/clients/{id}/invite", post(clients::actions::invite_people))
        .route("/clients/{id}/remove-person", post(clients::actions::remove_person))
        .route("/clients/{id}/delete-preview", get(clients::actions::delete_preview))
        .route("/clients/{id}/delete", post(clients::actions::delete_client))
        .route("/client-orgs", post(clients::actions::create_org))
        .route("/client-orgs/{id}/setup", post(clients::actions::setup_org))
        .route("/client-orgs/{id}/delete-preview", get(clients::actions::org_delete_preview))
        .route("/client-orgs/{id}/delete", post(clients::actions::delete_org))
        .route("/client-orgs/{id}/invite", post(clients::actions::org_invite))
        .route("/client-orgs/{id}/access", post(clients::actions::set_access))
        .route("/client-orgs/{id}/link", post(clients::actions::link_finance))
        .route("/client-orgs/{id}/updates", post(clients::actions::post_update))
        .route("/client-orgs/{id}/approval", post(clients::actions::send_for_approval))
        .route("/client-orgs/{id}/channel", post(clients::actions::create_channel))
        .route("/client-users/{id}/remove", post(clients::actions::remove_user))
        .route("/client-invites/{id}/revoke", post(clients::actions::revoke_invite))
        .route("/subcontractors", get(subk::page))
        .route("/subcontractors/{id}", post(subk::update))
        .route("/subcontractors/{id}/contract", post(subk::set_contract))
        .route("/subcontractors/{id}/send", post(subk::send))
        .route("/subcontractors/{id}/invite", post(subk::invite))
        .route("/subcontractors/{id}/end", post(subk::end))
        .route("/subcontractors/{id}/delete", post(subk::delete))
        .route("/portal/overview", get(portal::overview))
        .route("/portal/boards", get(portal::boards))
        .route("/portal/boards/{id}", get(portal::board))
        .route("/portal/tasks/{id}", get(portal::task))
        .route("/portal/tasks/{id}/comments", post(portal::add_comment))
        .route("/portal/tasks/{id}/approve", post(portal::approve))
        .route("/portal/tasks/{id}/changes", post(portal::request_changes))
        .route("/portal/invoices", get(portal::invoices))
        .route("/portal/invoices/{id}/pdf", get(portal::invoice_pdf))
        .route("/portfolio", get(portfolio::page))
        .route("/portfolio/export", get(portfolio::export))
        .route("/boards/comment-files", post(comment_files::upload))
        .route("/boards/comment-files/{id}", get(comment_files::serve))
        .route("/boards/comment-files/{id}/discard", post(comment_files::discard))
        .route("/portal/contracts", get(portal::contracts))
        .route("/boards/{id}/share", post(clients::actions::share_board))
        .route("/tasks/{id}/withdraw-approval", post(clients::actions::withdraw_approval))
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
        // Finance → Profit and Budgets
        .route("/finance/profit", get(finance_profit::tab))
        .route("/finance/profit/export", get(finance_profit::export))
        .route("/finance/budgets", get(finance_budgets::tab).post(finance_budgets::save))
        .route("/finance/budgets/first", get(finance_budgets::first))
        .route("/finance/payroll", get(finance_payroll::page))
        .route("/payroll/rates/{id}", get(finance_payroll::rates))
        .route("/payroll/rate", post(finance_payroll::set_rate))
        .route("/payroll/close", post(finance_payroll::close))
        .route("/payroll/export", get(finance_payroll::export))
        .route("/payroll/lines/{id}/payments", post(finance_payroll::record_payment))
        .route("/finance/bills", get(finance_bills::page))
        .route("/bills/{id}/approve", post(finance_bills::approve))
        .route("/bills/{id}/reject", post(finance_bills::reject))
        .route("/bills/{id}/payments", post(finance_bills::record_payment))
        .route("/my-invoices", get(finance_bills::mine).post(finance_bills::create))
        .route("/my-invoices/preview", post(finance_bills::preview))
        .route("/my-invoices/{id}", post(finance_bills::update))
        .route("/my-invoices/{id}/delete", post(finance_bills::delete))
        .route("/my-invoices/{id}/submit", post(finance_bills::submit))
        .route("/subcontractor-invoices/{id}/file", get(finance_bills::file).post(finance_bills::upload).layer(axum::extract::DefaultBodyLimit::max(10 * 1024 * 1024 + 64 * 1024)))
        .route("/subcontractor-invoices/{id}/file/remove", post(finance_bills::remove_file))
        .route("/finance/expenses", get(finance_expenses::page))
        .route("/expenses", get(finance_expenses::mine).post(finance_expenses::create))
        .route("/expenses/{id}", post(finance_expenses::update))
        .route("/expenses/{id}/delete", post(finance_expenses::delete))
        .route("/expenses/{id}/submit", post(finance_expenses::submit))
        .route("/expenses/{id}/approve", post(finance_expenses::approve))
        .route("/expenses/{id}/reject", post(finance_expenses::reject))
        .route("/expenses/{id}/payments", post(finance_expenses::record_payment))
        .route("/expenses/{id}/receipt", get(finance_expenses::receipt).post(finance_expenses::upload).layer(axum::extract::DefaultBodyLimit::max(10 * 1024 * 1024 + 64 * 1024)))
        .route("/expenses/{id}/receipt/remove", post(finance_expenses::remove_receipt))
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
        .route("/comments/{id}/edit", post(tasks::edit_comment))
        .route("/comments/{id}/delete", post(tasks::delete_comment))
        .route("/tasks/{id}/duplicate", post(tasks::duplicate))
        .route("/tasks/{id}/move-targets", get(tasks::move_targets))
        .route("/tasks/{id}/move-board", post(tasks::move_board))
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
        // Settings (account & security, notifications, workspace settings, invoicing, trading names, Wise, audit log)
        .route("/settings/nav", get(settings_account::nav))
        .route("/settings/account", get(settings_account::account))
        .route("/settings/profile", post(settings_account::profile).layer(axum::extract::DefaultBodyLimit::max(1024 * 1024)))
        .route("/settings/clocks", post(settings_account::clocks))
        .route("/settings/company", post(settings_account::save_company))
        .route("/settings/password", post(settings_account::change_password))
        .route("/settings/sign-out-everywhere", post(settings_account::sign_out_everywhere))
        .route("/settings/2fa/start", post(settings_mfa::start))
        .route("/settings/2fa/confirm", post(settings_mfa::confirm))
        .route("/settings/2fa/recovery-codes", post(settings_mfa::new_codes))
        .route("/settings/2fa/disable", post(settings_mfa::disable))
        .route("/settings/notifications", get(settings_account::notifications).post(settings_account::save_notifications))
        .route("/settings/notifications/pause", post(settings_account::pause))
        .route("/settings/modules", get(settings_workspace::modules_page).post(settings_workspace::set_module))
        .route("/settings/calendar-feeds", post(settings_workspace::set_calendar_feeds))
        .route("/settings/assistant", post(settings_workspace::set_assistant))
        .route("/settings/slack/disconnect", post(settings_workspace::disconnect_slack))
        .route("/settings/integrations", get(settings_workspace::integrations_page))
        .route("/settings/integrations/remove", post(settings_workspace::remove_key))
        .route("/settings/integrations/set", post(settings_workspace::set_key))
        .route("/settings/integrations/test", post(settings_workspace::test_integration))
        .route("/settings/integrations/model", post(settings_workspace::set_model))
        .route("/settings/mcp", get(settings_workspace::mcp_page).post(settings_workspace::set_mcp))
        .route("/settings/mcp/tokens", post(settings_workspace::create_token))
        .route("/settings/mcp/tokens/{id}/revoke", post(settings_workspace::revoke_token))
        .route("/settings/roles", get(settings_workspace::roles_page))
        .route("/settings/approvals", get(settings_workspace::approvals_page).post(settings_workspace::save_approvals))
        .route("/settings/time-rules", get(settings_workspace::time_rules_page).post(settings_workspace::save_time_rules))
        .route("/settings/setup", get(settings_workspace::setup_page))
        .route("/settings/audit", get(settings_workspace::audit_page))
        .route("/audit/export", get(settings_workspace::audit_export))
        .route("/settings/invoicing", get(settings_money::invoicing_page).post(settings_money::save_invoicing))
        .route("/settings/wise", get(settings_money::wise_page).post(settings_money::save_wise))
        .route("/settings/trading-names", get(settings_money::trading_page).post(settings_money::save_trading))
        .route("/settings/trading-names/preset", post(settings_money::create_preset))
        .route("/settings/trading-names/{id}/remove", post(settings_money::remove_trading))
        .route("/settings/trading-names/{id}/check-dns", post(settings_money::check_domain))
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
        // Chat
        .route("/chat", get(chat::index))
        .route("/chat/nav", get(chat::nav_list))
        .route("/chat/search", get(chat::search))
        .route("/chat/direct", post(chat::direct))
        .route("/chat/channels", post(chat::create_channel))
        .route("/chat/channels/{id}", get(chat::page))
        .route("/chat/channels/{id}/poll", get(chat::poll))
        .route("/chat/channels/{id}/older", get(chat::older))
        .route("/chat/channels/{id}/messages", post(chat::send))
        .route("/chat/channels/{id}/typing", post(chat::typing))
        .route("/chat/channels/{id}/read", post(chat::read))
        .route("/chat/channels/{id}/pin", post(chat::pin))
        .route("/chat/channels/{id}/delete", post(chat::delete_channel))
        .route("/chat/channels/{id}/members", get(chat::members).post(chat::add_member))
        .route("/chat/channels/{id}/members/{user}/delete", post(chat::remove_member))
        .route("/chat/channels/{id}/files", get(chat_files::files))
        .route("/chat/channels/{id}/shareables", get(chat_refs::shareables))
        .route("/chat/channels/{id}/refs", post(chat_refs::refs))
        .route("/chat/threads/{id}", get(chat::thread))
        .route("/chat/messages/{id}/edit", post(chat::edit))
        .route("/chat/messages/{id}/delete", post(chat::delete_message))
        .route("/chat/messages/{id}/react", post(chat::react))
        .route("/chat/upload", post(chat_files::upload).layer(axum::extract::DefaultBodyLimit::max(100 * 1024 * 1024)))
        .route("/chat/files/{id}", get(chat_files::file))
        // === live ===
        .route("/live", get(live_api::poll))
        .route("/nav-counts", get(live_api::nav_counts))
        .route("/nav-menu", get(live_api::nav_menu))
        .route("/inbox", get(live_api::inbox))
        .route("/inbox/read-all", post(live_api::inbox_read_all))
        .route("/inbox/{id}/read", post(live_api::inbox_read))
        .route("/realtime/report", post(live_api::realtime_report))
        .route("/client-error", post(live_api::client_error))
        .route("/push/device", post(live_api::device_register).delete(live_api::device_remove))
        // === access ===
        .route("/auth/register", get(access_register::page).post(access_register::register))
        .route("/auth/expired", get(access_account::expired))
        .route("/auth/login/mfa/ticket", get(access_account::mfa_ticket))
        .route("/auth/login/mfa/cancel", post(access_account::mfa_cancel))
        .route("/auth/sso", get(access_sso::public))
        .route("/auth/sso/start", get(access_sso::start))
        .route("/auth/sso/callback", get(access_sso::callback))
        .route("/account", get(access_account::page))
        .route("/account/password", post(access_account::change_password))
        .route("/account/sign-out-everywhere", post(access_account::sign_out_everywhere))
        .route("/account/email", post(access_account::set_email))
        // === pages ===
        .route("/help", get(pages_help::list))
        .route("/help/{slug}", get(pages_help::doc))
        .route("/shared", get(pages_shared::overview))
        .route("/shared/reports/{id}", get(pages_shared::report))
        .route("/shared/notes", post(pages_shared::create))
        .route("/shared/notes/{id}", get(pages_shared::note).post(pages_shared::save))
        .route("/boards/{id}/finances", get(pages_finances::page).post(pages_finances::save))
        .route("/timesheet/rules", get(pages_misc::time_rules))
        .route("/contracts/{id}/preview-page", get(pages_misc::contract_preview))
        .route("/invoice-page/{id}", get(pages_misc::invoice_page))
        .route("/import", post(pages_import::import).layer(axum::extract::DefaultBodyLimit::max(pages_import::MAX_IMPORT_BYTES + 64 * 1024)))
        // === email ===
        .route("/auth/forgot", post(email_reset::request))
        .route("/auth/reset", get(email_reset::status).post(email_reset::reset))
        .route("/mail/status", get(email_invoices::status))
        .route("/mail/test", post(email_invoices::test))
        .route("/invoices/{id}/email", post(email_invoices::send_invoice))
        .route("/invoices/{id}/remind", post(email_invoices::remind_now))
        // === mobile ===
        .route("/mobile/shell", get(mobile_shell::shell))
        .route("/mobile/today", get(mobile_shell::today))
        // === times-mobile ===
        .route("/times/mobile/approvals", get(times_mobile::approvals))
        .route("/times/mobile/people", get(times_mobile::people))
        // === api ===
        .nest("/v1", api_v1::router())
        .route("/mcp", post(api_mcp::post).get(api_mcp::not_allowed).delete(api_mcp::not_allowed))
        .route("/ask", get(api_ai::availability).post(api_ai::ask))
        .route("/ask/confirm", post(api_ai::confirm))
        .route("/ask/cancel", post(api_ai::cancel))
        // === wise ===
        .route("/wise/webhook", post(wise_matching::webhook))
        .route("/wise/to-check", get(wise_matching::to_check_page))
        .route("/wise/payments/{id}/assign", post(wise_matching::assign))
        .route("/wise/payments/{id}/dismiss", post(wise_matching::dismiss))
        .route("/wise/check-now", post(wise_matching::check_now))
        .route("/settings/wise/refresh", post(wise_matching::refresh_connection))
        .route("/settings/wise/matching", post(wise_matching::turn_on))
        .route("/settings/wise/transfer-webhook", post(wise_matching::set_up_transfer_webhook))
        .route("/wise/bank/form", post(wise_payouts::bank_form))
        .route("/wise/bank/save", post(wise_payouts::bank_save))
        .route("/bills/{id}/wise", post(wise_payouts::pay_bill))
        .route("/bill-payments/{id}/refresh", post(wise_payouts::refresh_bill_payment))
        .route("/expenses/{id}/wise", post(wise_payouts::pay_expense))
        .route("/payroll/lines/{id}/wise", post(wise_payouts::pay_payroll_line))
        .route("/payroll/wise", post(wise_payouts::pay_period))
        .route("/payouts/{id}/refresh", post(wise_payouts::refresh_payout))
        // === avatars ===
        .route("/avatar/{id}", get(avatars::avatar))
        // === search ===
        .route("/search", get(search_api::search))
        .route("/search/palette", get(search_api::palette))
        // === e2ee === keys, devices, to-device messages, key backup; encrypted chat receipts and timers
        .route("/e2ee/me", get(e2ee::me))
        .route("/e2ee/identity", post(e2ee::identity))
        .route("/e2ee/devices", post(e2ee::add_device))
        .route("/e2ee/devices/{id}/keys", post(e2ee::upload_keys))
        .route("/e2ee/devices/{id}/delete", post(e2ee::delete_device))
        .route("/e2ee/query", post(e2ee::query))
        .route("/e2ee/claim", post(e2ee::claim))
        .route("/e2ee/to-device", get(e2ee::inbox).post(e2ee::send_to_device))
        .route("/e2ee/to-device/ack", post(e2ee::ack))
        .route("/e2ee/backup", get(e2ee::get_backup).post(e2ee::put_backup).layer(axum::extract::DefaultBodyLimit::max(16 * 1024 * 1024)))
        .route("/e2ee/channels/{id}", get(e2ee_chat::channel_info))
        .route("/e2ee/channels/{id}/timer", post(e2ee_chat::set_timer))
        .route("/e2ee/receipts", post(e2ee_chat::receipts))
        .fallback(|| async { ApiError::not_found("Not found") })
        // board:changed after writes to a board, its tasks, columns, checklists and comments.
        .layer(middleware::from_fn_with_state(state.clone(), live_api::track_boards));

    // === email === invoice and time tracking reminders (server.ts startInvoiceReminders / startTimeReminders)
    email_jobs::start(state.db.clone());

    wise_matching::start(state.db.clone()); // === wise === (matching job + transfer webhook check)

    // === e2ee === the encrypted chat tables (additive SQL) and the disappearing-messages job
    migrations_extra::run(&state.db).await;
    e2ee_chat::start(state.db.clone());

    let dist = std::env::var("WEB_DIST").unwrap_or_else(|_| "web/dist".into());
    // The release build stores brotli / zstd / gzip copies next to the web files (deploy.yml): served as they are,
    // the best one the browser accepts, so the big .wasm goes out much smaller with no work per request.
    let web = ServeDir::new(&dist).precompressed_br().precompressed_zstd().precompressed_gzip()
        .fallback(ServeFile::new(format!("{dist}/index.html")).precompressed_br().precompressed_zstd().precompressed_gzip());
    let app = Router::new()
        .nest("/api", api)
        .fallback_service(web)
        .layer(middleware::from_fn(static_cache))
        // === avatars ===
        .layer(middleware::from_fn_with_state(state.clone(), avatars::with_photos))
        .layer(middleware::from_fn(same_origin))
        .with_state(state);

    let port: u16 = std::env::var("PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(4100);
    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    println!("omnexiar-server on http://localhost:{port} (web from {dist})");
    let listener = tokio::net::TcpListener::bind(addr).await.unwrap();
    axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await.unwrap();
}

/// Writes must come from this site: a POST whose Origin isn't this host is refused (CSRF guard on top of SameSite=Lax).
/// Browser caching for the web app. Trunk names the app files with a content hash (omnexiar-web-<hash>.js/.wasm/.css),
/// so a new build always has new names: those are cached for a year without re-checking. Everything else outside
/// /api (index.html, the app's routes) is re-checked each time, so a deploy shows up on the next load.
async fn static_cache(req: Request, next: Next) -> Response {
    let path = req.uri().path().to_string();
    let mut res = next.run(req).await;
    if path.starts_with("/api/") || !res.status().is_success() || res.headers().contains_key(axum::http::header::CACHE_CONTROL) {
        return res;
    }
    let name = path.rsplit('/').next().unwrap_or("");
    let hashed = name.rsplit_once('.').and_then(|(stem, _)| stem.rsplit_once('-')).map(|(_, h)| h.trim_end_matches("_bg")).is_some_and(|h| h.len() == 16 && h.bytes().all(|b| b.is_ascii_hexdigit()));
    let value = if hashed { "public, max-age=31536000, immutable" } else { "no-cache" };
    res.headers_mut().insert(axum::http::header::CACHE_CONTROL, axum::http::HeaderValue::from_static(value));
    // The same file goes out as brotli, zstd, gzip or plain depending on the browser: caches (Cloudflare) must keep them apart.
    res.headers_mut().insert(axum::http::header::VARY, axum::http::HeaderValue::from_static("Accept-Encoding"));
    res
}

async fn same_origin(req: Request, next: Next) -> Response {
    // === api === The native app API and the MCP endpoint never read cookies (bearer tokens only), so there is no
    // session to forge; the MCP endpoint checks a browser Origin itself.
    let bearer_only = req.uri().path().starts_with("/api/v1/") || req.uri().path() == "/api/mcp";
    // === wise === Wise's webhook comes from Wise (no Origin); it is checked by its RSA signature instead.
    let signed_webhook = req.uri().path() == "/api/wise/webhook";
    if !bearer_only && !signed_webhook && req.method() != Method::GET && req.method() != Method::HEAD {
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
