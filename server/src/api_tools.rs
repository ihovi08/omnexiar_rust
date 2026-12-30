//! The tool registry shared by Ask Omnexiar and the MCP server (src/lib/ai/tools). Read tools run the same permission
//! filters the app uses; write tools never write in `prepare` (they only check and describe the change) and `execute`
//! goes through the app's existing Rust handlers as the person, so every permission check, validation and audit entry
//! still applies. No tool returns pay rates, salaries, client billing amounts, password hashes or tokens, and there
//! are no delete tools.
use crate::auth::Me;
use crate::{util, ApiError, Shared};
use axum::http::StatusCode;
use chrono::{Duration, NaiveDateTime};
use serde_json::{json, Map, Value};

#[path = "api_tools_write.rs"]
mod write;
#[path = "api_tools_tasks.rs"]
mod tasks;
pub use write::{execute_write, prepare_write};

// ───────────── Context and errors ─────────────

/// buildToolCtx(): who is asking, which modules are on, and "now".
pub struct Ctx { pub me: Me, pub email: String, pub modules: Map<String, Value>, pub now: NaiveDateTime }
impl Ctx {
    pub async fn new(state: &Shared, me: Me) -> Result<Ctx, ApiError> {
        let email: String = sqlx::query_scalar(r#"select email from "User" where id = $1"#).bind(&me.id).fetch_optional(&state.db).await?.unwrap_or_default();
        let modules = crate::settings_account::modules(&state.db).await?;
        Ok(Ctx { me, email, modules, now: util::now() })
    }
    fn on(&self, m: &str) -> bool { self.modules.get(m).and_then(Value::as_bool).unwrap_or(false) }
    fn manager(&self) -> bool { self.me.privileged() }
    fn see_pay(&self) -> bool { self.me.role == "ADMIN" || self.me.role == "FINANCE" }
    fn owner(&self) -> bool { self.me.role == "ADMIN" }
}

/// ToolError: a message the caller (the model, the MCP client or the person) can act on.
#[derive(Debug)]
pub struct ToolErr(pub String);
impl From<ApiError> for ToolErr {
    /// act(): an action's own message passes through; anything unexpected becomes "Something went wrong.".
    fn from(e: ApiError) -> Self {
        if e.0 == StatusCode::INTERNAL_SERVER_ERROR || e.1.chars().count() > 300 { eprintln!("[ai] action failed: {}", e.1); ToolErr("Something went wrong.".into()) } else { ToolErr(e.1) }
    }
}
impl From<sqlx::Error> for ToolErr {
    fn from(e: sqlx::Error) -> Self { ApiError::from(e).into() }
}
pub type TR<T> = Result<T, ToolErr>;
fn terr(m: impl Into<String>) -> ToolErr { ToolErr(m.into()) }

// ───────────── The registry ─────────────

pub struct Tool {
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    /// None for read tools; the write area ("tasks", "automations", "templates", "onboarding", "settings") otherwise.
    pub area: Option<&'static str>,
    /// MCP: a token sees a read tool when it holds any of these scopes.
    pub granted_by: &'static [&'static str],
}
impl Tool { pub fn is_read(&self) -> bool { self.area.is_none() } }

const fn read(name: &'static str, title: &'static str, granted_by: &'static [&'static str], description: &'static str) -> Tool {
    Tool { name, title, description, area: None, granted_by }
}
const fn write(name: &'static str, title: &'static str, area: &'static str, description: &'static str) -> Tool {
    Tool { name, title, description, area: Some(area), granted_by: &[] }
}

pub const TOOLS: [Tool; 26] = [
    read("list_my_tasks", "My tasks", &["read"], "Tasks assigned to the person asking. filter: open (not in a board's last column), overdue, due_this_week, or done_recently (moved to done in the last 14 days)."),
    read("search_tasks", "Search tasks", &["read"], "Search task titles (any case) on the boards this person can open. Returns each task's id (for update_task), status, assignee and due date."),
    read("get_hours", "Hours tracked", &["read"], "Hours tracked between two dates (inclusive), total and billable, split by board. Without person: the asker's own hours. Managers can ask about their reports, owners about anyone; others only themselves."),
    read("get_timesheets", "Timesheets", &["read"], "The asker's own 2-week pay periods (current and previous: status and hours), and — for people who approve timesheets — the timesheets waiting for them."),
    read("list_time_off", "Time off", &["read"], "Upcoming and recent time off (last 30 days onwards) for the asker and, for managers/owners, the people they look after. Includes pending requests."),
    read("list_contracts", "Contracts", &["read:contracts"], "Contracts the asker can see (managers and owners: all; others: ones they created or must sign), with signing progress. Optional status and title search."),
    read("list_invoices", "Invoices", &["read:finance"], "Client invoices with status (draft, sent, overdue, paid), totals and due dates. Optional client name filter."),
    read("list_boards", "Boards", &["read"], "Boards this person can open, with their ids and column ids (in board order; the last column is Done). holds_tasks is true for boards that take tasks (projects hold boards, not tasks). can_manage is true when they may add automations. Optional name filter (any case)."),
    read("list_people", "People", &["read"], "Active team members with their ids, names and job titles (for assigning or notifying someone in an automation)."),
    read("list_channels", "Chat channels", &["read"], "Chat channels this person can post in, with their ids (for an automation that posts a message)."),
    read("list_automations", "Board automations", &["read"], "The automations on one board: id, name, whether it is on, what triggers it, what it does and how often it ran."),
    read("get_workspace_settings", "Workspace settings", &["read"], "Workspace settings for owners: which modules are on, timesheet approval rules, time tracking rules, company name and time zone. Pay multiples are not included."),
    read("list_contract_templates", "Contract templates", &["read:contracts", "write:onboarding", "write:templates"], "Published contract templates with their ids, type and the variables someone must fill in (automatic ones such as the signer's name are left out)."),
    read("list_clients", "Clients", &["read:finance", "write:onboarding"], "Clients with their ids, currency, payment terms and the people recorded for each (name and email). No rates or invoice totals. Optional name filter."),
    write("create_tasks", "Create tasks", "tasks", "Propose one or more tasks (up to 20, for example a whole workflow) on one board, filling in any card fields the person asked for: column, description, priority (new tasks are Low unless asked), assignee, start and due dates, estimate, labels, checklist items and a Blocked reason. Get the board and column ids from list_boards (a board with holds_tasks true) and person ids from list_people first. The person confirms before anything is created."),
    write("update_task", "Change a task", "tasks", "Propose changes to one existing task: rename, move to another column, description, priority, assignee, start and due dates, estimate, labels (replaces them), add checklist items, or set or clear Blocked. null clears a field. Get the task id from search_tasks or list_my_tasks. The person confirms first."),
    write("create_automation", "Add an automation", "automations", "Propose a new automation rule for a board (when something happens to a task, do something). Get column ids from list_boards for this board, people from list_people and channels from list_channels first. The person confirms before anything is saved."),
    write("set_automation_enabled", "Turn an automation on or off", "automations", "Propose switching an existing board automation on or off (get the automation id from list_automations). The person confirms first."),
    write("create_board_template", "Create a board template", "templates", "Propose a reusable board template: an ordinary board (named with the suffix “ — template”) with the given columns, ready to duplicate for new projects. 2 to 8 columns. The person confirms first."),
    write("create_contract_template", "Create a contract template", "templates", "Propose a contract template as a draft (an owner reviews and publishes it later). body is Markdown: a line starting with \"## \" starts a section and {{variable}} placeholders are filled in when a contract is made. kind is optional: MILESTONES, FIXED, HOURLY, RETAINER or LEGAL."),
    write("create_note_template", "Create a note", "templates", "Propose a new Notes page from Markdown (for example a runbook or meeting template). Without space_id it goes to the person's private pages."),
    write("onboard_client", "Onboard a client", "onboarding", "Propose setting up a new client in one go: the client record, the people at the client, optionally a contract from a published template (saved as a draft, or sent when nothing is missing) and optionally portal invitations. Use list_contract_templates for template ids and variables. Contracts can only be created by owners. Steps run in order and a later failure is reported without undoing earlier steps."),
    write("create_contract_from_template", "Create a contract from a template", "onboarding", "Propose a contract for an existing client from a published template. Signers must be people already recorded for the client. It is saved as a draft unless send is true, nothing is missing and the template has no fee schedule. Use list_clients and list_contract_templates for ids."),
    write("invite_client_people", "Invite client people to the portal", "onboarding", "Propose emailing client-portal invitations to people already recorded for a client (all of them, or only the listed emails). Use list_clients for the id."),
    write("update_workspace_setting", "Change a workspace setting", "settings", "Owners only. Propose one change to a workspace setting. setting is one of: \"module\" (key: boards, time, contracts, invoicing, notes or chat; on: true/false), \"approval_rules\" (approver MANAGER|ADMIN, overtime flags daily/weekly/weekend/flagLongTimers/fixedPrice), \"time_rules\" (changes: only the time tracking rules to change, for example {\"requireNote\": true}; see get_workspace_settings for the names) or \"company\" (name, timezone). Not reachable through this tool, by design: overtime pay multiples, payroll currency, invoicing and VAT, Wise, trading names, roles, 2FA rules, integration keys and API tokens. The person confirms first."),
    write("update_my_notification_settings", "Change my notification settings", "settings", "Propose a change to the asking person's own notification settings (email, desktop, daily digest, quiet hours, mute weekends). It never changes anyone else's."),
];

pub fn find(name: &str) -> Option<&'static Tool> { TOOLS.iter().find(|t| t.name == name) }

/// tool.allowed(ctx): tools this person may not use are never offered.
pub fn allowed(t: &Tool, c: &Ctx) -> bool {
    match t.name {
        "list_my_tasks" | "search_tasks" | "list_boards" | "create_tasks" | "update_task" | "list_automations" | "create_automation" | "set_automation_enabled" | "create_board_template" => c.on("boards"),
        "get_hours" | "get_timesheets" | "list_time_off" => c.on("time"),
        "list_contracts" => c.on("contracts"),
        "list_invoices" => c.on("invoicing") && c.see_pay(),
        "list_people" | "update_my_notification_settings" => true,
        "list_channels" => c.on("chat"),
        "get_workspace_settings" | "update_workspace_setting" => c.owner(),
        "list_contract_templates" | "create_contract_template" | "create_contract_from_template" => c.on("contracts") && c.owner(),
        "list_clients" => c.see_pay() || c.manager(),
        "create_note_template" => c.on("notes"),
        "onboard_client" => c.see_pay(),
        "invite_client_people" => c.manager() || c.see_pay(),
        _ => false,
    }
}
pub fn tools_for(c: &Ctx) -> Vec<&'static Tool> { TOOLS.iter().filter(|t| allowed(t, c)).collect() }

/// Each tool's JSON Schema (what zod's toJSONSchema gives the model: draft-7, an object at the top).
pub fn input_schema(name: &str) -> Value {
    let s = |d: &str| json!({ "type": "string", "description": d });
    let none = json!({ "type": "object", "properties": {}, "additionalProperties": false });
    let query = json!({ "type": "object", "properties": { "query": { "type": "string", "maxLength": 80 } }, "additionalProperties": false });
    let id = json!({ "type": "string", "minLength": 1, "maxLength": 40 });
    let email = json!({ "type": "string", "format": "email", "maxLength": 160 });
    let vars = json!({ "type": "object", "propertyNames": { "type": "string" }, "additionalProperties": { "type": "string", "maxLength": 500 } });
    let priority = json!({ "type": "string", "enum": ["LOW", "MEDIUM", "HIGH", "URGENT"] });
    let nullable_id = json!({ "anyOf": [{ "type": "string", "minLength": 1, "maxLength": 40 }, { "type": "null" }] });
    let obj = |props: Value, req: &[&str]| json!({ "type": "object", "properties": props, "required": req, "additionalProperties": false });
    let lit = |v: &str| json!({ "type": "string", "const": v });
    match name {
        "list_my_tasks" => obj(json!({ "filter": { "type": "string", "enum": ["open", "overdue", "due_this_week", "done_recently"] } }), &["filter"]),
        "search_tasks" => obj(json!({ "query": s("Words from the task title") }), &["query"]),
        "create_tasks" | "update_task" => tasks::schema(name),
        "get_hours" => obj(json!({ "from": s("YYYY-MM-DD"), "to": s("YYYY-MM-DD (inclusive)"), "person": s("Name of a teammate, or 'team' for everyone the asker can see") }), &["from", "to"]),
        "get_timesheets" | "list_time_off" | "list_people" | "list_channels" | "get_workspace_settings" | "list_contract_templates" => none,
        "list_contracts" => json!({ "type": "object", "properties": { "status": { "type": "string", "enum": ["draft", "sent", "completed", "declined", "voided", "waiting_for_me", "all"] }, "query": { "type": "string" } }, "additionalProperties": false }),
        "list_invoices" => json!({ "type": "object", "properties": { "status": { "type": "string", "enum": ["draft", "sent", "overdue", "paid", "unpaid", "all"] }, "client": { "type": "string" } }, "additionalProperties": false }),
        "list_boards" | "list_clients" => query,
        "list_automations" => obj(json!({ "board_id": id }), &["board_id"]),
        "create_automation" => obj(json!({
            "board_id": id,
            "rule": obj(json!({
                "name": { "type": "string", "minLength": 1, "maxLength": 80 },
                "trigger": { "oneOf": [
                    obj(json!({ "type": lit("TASK_MOVED"), "columnId": nullable_id }), &["type", "columnId"]),
                    obj(json!({ "type": lit("TASK_CREATED") }), &["type"]),
                    obj(json!({ "type": lit("TASK_ASSIGNED") }), &["type"]),
                    obj(json!({ "type": lit("PRIORITY_CHANGED"), "priority": { "anyOf": [priority, { "type": "null" }] } }), &["type", "priority"]),
                    obj(json!({ "type": lit("CHECKLIST_COMPLETED") }), &["type"]),
                    obj(json!({ "type": lit("BLOCKER_ADDED") }), &["type"]),
                ] },
                "conditions": { "type": "array", "maxItems": 3, "items": { "oneOf": [
                    obj(json!({ "type": lit("PRIORITY_IS"), "priority": priority }), &["type", "priority"]),
                    obj(json!({ "type": lit("LABEL_HAS"), "label": { "type": "string", "minLength": 1, "maxLength": 40 } }), &["type", "label"]),
                    obj(json!({ "type": lit("ASSIGNEE_IS"), "userId": nullable_id }), &["type", "userId"]),
                    obj(json!({ "type": lit("IN_COLUMN"), "columnId": id }), &["type", "columnId"]),
                ] } },
                "actions": { "type": "array", "minItems": 1, "maxItems": 5, "items": { "oneOf": [
                    obj(json!({ "type": lit("ASSIGN"), "userId": id }), &["type", "userId"]),
                    obj(json!({ "type": lit("SET_PRIORITY"), "priority": priority }), &["type", "priority"]),
                    obj(json!({ "type": lit("MOVE_TO"), "columnId": id }), &["type", "columnId"]),
                    obj(json!({ "type": lit("NOTIFY"), "to": { "type": "string", "enum": ["ASSIGNEE", "CREATOR", "OWNER", "USER"] }, "userId": nullable_id }), &["type", "to"]),
                    obj(json!({ "type": lit("ADD_LABEL"), "label": { "type": "string", "minLength": 1, "maxLength": 40, "pattern": "^[^,]+$" } }), &["type", "label"]),
                    obj(json!({ "type": lit("SET_DUE_IN"), "days": { "type": "integer", "minimum": 0, "maximum": 365 } }), &["type", "days"]),
                    obj(json!({ "type": lit("CLEAR_BLOCKER") }), &["type"]),
                    obj(json!({ "type": lit("POST_IN"), "channelId": id }), &["type", "channelId"]),
                ] } },
            }), &["name", "trigger", "conditions", "actions"]),
        }), &["board_id", "rule"]),
        "set_automation_enabled" => obj(json!({ "automation_id": id, "enabled": { "type": "boolean" } }), &["automation_id", "enabled"]),
        "create_board_template" => obj(json!({
            "name": { "type": "string", "minLength": 1, "maxLength": 70 },
            "description": { "type": "string", "maxLength": 300 },
            "color": { "type": "string", "enum": write::BOARD_COLORS },
            "columns": { "type": "array", "minItems": 2, "maxItems": 8, "items": obj(json!({ "name": { "type": "string", "minLength": 1, "maxLength": 40 } }), &["name"]) },
        }), &["name", "columns"]),
        "create_contract_template" => obj(json!({
            "name": { "type": "string", "minLength": 3, "maxLength": 120 },
            "body": { "type": "string", "minLength": 20, "maxLength": 100000 },
            "kind": { "type": "string", "enum": crate::contract_text::KINDS },
        }), &["name", "body"]),
        "create_note_template" => obj(json!({
            "title": { "type": "string", "minLength": 1, "maxLength": 180 },
            "markdown": { "type": "string", "minLength": 1, "maxLength": 60000 },
            "space_id": id,
        }), &["title", "markdown"]),
        "onboard_client" => obj(json!({
            "client": obj(json!({
                "name": { "type": "string", "minLength": 1, "maxLength": 80 }, "billing_email": email,
                "billing_contact": { "type": "string", "maxLength": 80 }, "currency": { "type": "string", "minLength": 3, "maxLength": 3 },
                "payment_terms_days": { "type": "integer", "minimum": 0, "maximum": 120 }, "country": { "type": "string", "minLength": 2, "maxLength": 2 },
            }), &["name"]),
            "people": { "default": [], "type": "array", "maxItems": 20, "items": obj(json!({ "name": { "type": "string", "minLength": 1, "maxLength": 80 }, "email": email, "role": { "type": "string", "maxLength": 80 } }), &["name", "email"]) },
            "contract": obj(json!({
                "template_id": id, "title": { "type": "string", "minLength": 3, "maxLength": 200 },
                "signer_emails": { "type": "array", "minItems": 1, "maxItems": 20, "items": email },
                "include_me": { "type": "boolean" }, "variables": vars, "send": { "type": "boolean" },
            }), &["template_id", "signer_emails"]),
            "invite_to_portal": { "type": "boolean" },
        }), &["client"]),
        "create_contract_from_template" => obj(json!({
            "client_id": id, "template_id": id, "title": { "type": "string", "minLength": 3, "maxLength": 200 },
            "signer_emails": { "type": "array", "minItems": 1, "maxItems": 20, "items": email },
            "include_me": { "type": "boolean" }, "variables": vars, "send": { "type": "boolean" },
        }), &["client_id", "template_id", "signer_emails"]),
        "invite_client_people" => obj(json!({ "client_id": id, "emails": { "type": "array", "maxItems": 20, "items": email } }), &["client_id"]),
        "update_workspace_setting" => json!({
            "type": "object",
            "properties": {
                "setting": { "type": "string", "enum": ["module", "approval_rules", "time_rules", "company"] },
                "key": { "type": "string", "enum": ["boards", "time", "contracts", "invoicing", "notes", "chat"] },
                "on": { "type": "boolean" },
                "approver": { "type": "string", "enum": ["MANAGER", "ADMIN"] },
                "overtime": { "type": "object", "properties": { "daily": { "type": "boolean" }, "weekly": { "type": "boolean" }, "weekend": { "type": "boolean" }, "flagLongTimers": { "type": "boolean" }, "fixedPrice": { "type": "boolean" } }, "additionalProperties": false },
                "changes": { "type": "object", "properties": write::time_change_props(), "additionalProperties": false },
                "name": { "type": "string", "minLength": 1, "maxLength": 120 },
                "timezone": { "type": "string", "maxLength": 64 },
            },
            "required": ["setting"], "additionalProperties": false,
        }),
        "update_my_notification_settings" => json!({ "type": "object", "properties": {
            "emailOn": { "type": "boolean" }, "desktopOn": { "type": "boolean" }, "dailyDigest": { "type": "boolean" }, "quietHours": { "type": "boolean" }, "muteWeekends": { "type": "boolean" },
        }, "additionalProperties": false }),
        _ => none,
    }
}

// ───────────── Input checks (the zod schemas, with zod's messages) ─────────────

/// (path, message): read tools report "Invalid input: <message>", write tools "Invalid input: <path>: <message>".
pub(crate) type VR<T> = Result<T, (String, String)>;
pub(crate) fn kind_of(v: Option<&Value>) -> &'static str {
    match v {
        None => "undefined", Some(Value::Null) => "null", Some(Value::Bool(_)) => "boolean", Some(Value::Number(_)) => "number",
        Some(Value::String(_)) => "string", Some(Value::Array(_)) => "array", Some(Value::Object(_)) => "object",
    }
}
pub(crate) fn join(p: &str, k: &str) -> String { if p.is_empty() { k.to_string() } else { format!("{p}.{k}") } }
pub(crate) fn expected(p: &str, want: &str, got: Option<&Value>) -> (String, String) { (p.to_string(), format!("Invalid input: expected {want}, received {}", kind_of(got))) }
pub(crate) fn object<'a>(v: &'a Value, p: &str) -> VR<&'a Map<String, Value>> { v.as_object().ok_or_else(|| expected(p, "object", Some(v))) }
pub(crate) fn strict(o: &Map<String, Value>, keys: &[&str], p: &str) -> VR<()> {
    match o.keys().find(|k| !keys.contains(&k.as_str())) { Some(k) => Err((p.to_string(), format!("Unrecognized key: \"{k}\""))), None => Ok(()) }
}
/// z.string() (optionally .trim()) with min/max; missing → None.
pub(crate) fn opt_str(o: &Map<String, Value>, k: &str, p: &str, trim: bool, min: usize, max: usize) -> VR<Option<String>> {
    let path = join(p, k);
    match o.get(k) {
        None => Ok(None),
        Some(Value::String(s)) => {
            let s = if trim { s.trim().to_string() } else { s.clone() };
            let n = s.chars().count();
            if n < min { return Err((path, format!("Too small: expected string to have >={min} characters"))); }
            if n > max { return Err((path, format!("Too big: expected string to have <={max} characters"))); }
            Ok(Some(s))
        }
        other => Err(expected(&path, "string", other)),
    }
}
pub(crate) fn req_str(o: &Map<String, Value>, k: &str, p: &str, trim: bool, min: usize, max: usize) -> VR<String> {
    opt_str(o, k, p, trim, min, max)?.ok_or_else(|| expected(&join(p, k), "string", None))
}
pub(crate) fn opt_bool(o: &Map<String, Value>, k: &str, p: &str) -> VR<Option<bool>> {
    match o.get(k) { None => Ok(None), Some(Value::Bool(b)) => Ok(Some(*b)), other => Err(expected(&join(p, k), "boolean", other)) }
}
pub(crate) fn opt_enum(o: &Map<String, Value>, k: &str, p: &str, opts: &[&str]) -> VR<Option<String>> {
    match o.get(k) {
        None => Ok(None),
        Some(Value::String(s)) if opts.contains(&s.as_str()) => Ok(Some(s.clone())),
        _ => Err((join(p, k), format!("Invalid option: expected one of {}", opts.iter().map(|x| format!("\"{x}\"")).collect::<Vec<_>>().join("|")))),
    }
}
pub(crate) fn opt_int(o: &Map<String, Value>, k: &str, p: &str, min: i64, max: i64) -> VR<Option<i64>> {
    let path = join(p, k);
    match o.get(k) {
        None => Ok(None),
        Some(Value::Number(n)) => {
            let f = n.as_f64().unwrap_or(f64::NAN);
            if f.fract() != 0.0 { return Err((path, "Invalid input: expected int, received number".into())); }
            if f < min as f64 { return Err((path, format!("Too small: expected number to be >={min}"))); }
            if f > max as f64 { return Err((path, format!("Too big: expected number to be <={max}"))); }
            Ok(Some(f as i64))
        }
        other => Err(expected(&path, "number", other)),
    }
}
/// z.string().trim().toLowerCase().email().max(160)
pub(crate) fn email_of(v: &Value, p: &str) -> VR<String> {
    let Value::String(s) = v else { return Err(expected(p, "string", Some(v))) };
    let e = s.trim().to_lowercase();
    if !crate::contract_text::email_ok(&e) { return Err((p.to_string(), "Invalid email address".into())); }
    if e.chars().count() > 160 { return Err((p.to_string(), "Too big: expected string to have <=160 characters".into())); }
    Ok(e)
}
pub(crate) fn array<'a>(o: &'a Map<String, Value>, k: &str, p: &str, min: usize, max: usize) -> VR<Option<&'a Vec<Value>>> {
    let path = join(p, k);
    match o.get(k) {
        None => Ok(None),
        Some(Value::Array(a)) => {
            if a.len() < min { return Err((path, format!("Too small: expected array to have >={min} items"))); }
            if a.len() > max { return Err((path, format!("Too big: expected array to have <={max} items"))); }
            Ok(Some(a))
        }
        other => Err(expected(&path, "array", other)),
    }
}
fn read_input(e: (String, String)) -> ToolErr { terr(format!("Invalid input: {}", e.1)) }

// ───────────── Small helpers ─────────────

const MAX_ROWS: i64 = 40;
const LIST_ROWS: i64 = 50;
/// toISOString().slice(0, 10) of a stored (UTC) timestamp.
fn day(d: Option<NaiveDateTime>) -> Value { d.map(|d| json!(d.format("%Y-%m-%d").to_string())).unwrap_or(Value::Null) }
/// A JS number: whole values without ".0".
pub(crate) fn jnum(f: f64) -> Value { if f.fract() == 0.0 && f.abs() < 1e15 { json!(f as i64) } else { json!(f) } }
fn hours(sec: i64) -> Value { jnum(((sec as f64 / 3600.0) * 100.0).round() / 100.0) }
fn start_today(c: &Ctx) -> NaiveDateTime { crate::shared::local_midnight(crate::shared::local_date(c.now)) }
/// Seconds of an entry, counting a running timer up to now.
fn secs(c: &Ctx, started: NaiveDateTime, ended: Option<NaiveDateTime>, dur: i32) -> i64 {
    if ended.is_some() { dur as i64 } else { (c.now - started).num_seconds().max(0) }
}

async fn scoped_people(state: &Shared, c: &Ctx) -> TR<Vec<(String, String)>> {
    let ids = crate::team::scope_user_ids(state, &c.me).await?;
    Ok(sqlx::query_as(r#"select id, name from "User" where id = any($1)"#).bind(&ids).fetch_all(&state.db).await?)
}
fn match_person<'a>(people: &'a [(String, String)], q: &str) -> Option<&'a (String, String)> {
    let t = q.trim().to_lowercase();
    people.iter().find(|p| p.1.to_lowercase() == t).or_else(|| people.iter().find(|p| p.1.to_lowercase().contains(&t)))
}

/// ruleNames(): the board's columns, active staff and non-direct channels, for describing a rule.
pub(crate) struct Names { pub columns: Vec<(String, String)>, pub users: Vec<(String, String)>, pub channels: Vec<(String, String)> }
impl Names {
    pub async fn load(db: &sqlx::PgPool, board: &str) -> TR<Names> {
        Ok(Names {
            columns: sqlx::query_as(r#"select id, name from "Column" where "boardId" = $1"#).bind(board).fetch_all(db).await?,
            users: sqlx::query_as(r#"select id, name from "User" where active and role <> 'CLIENT'"#).fetch_all(db).await?,
            channels: sqlx::query_as(r#"select id, name from "Channel" where not "isDirect""#).fetch_all(db).await?,
        })
    }
    fn get<'a>(list: &'a [(String, String)], id: &str) -> Option<&'a str> { list.iter().find(|x| x.0 == id).map(|x| x.1.as_str()) }
    pub fn column(&self, id: &str) -> Option<&str> { Self::get(&self.columns, id) }
    pub fn user(&self, id: &str) -> Option<&str> { Self::get(&self.users, id) }
    pub fn channel(&self, id: &str) -> Option<&str> { Self::get(&self.channels, id) }
}
fn cap(p: &str) -> String { let mut c = p.chars(); c.next().map(|f| f.to_string() + &c.as_str().to_lowercase()).unwrap_or_default() }
fn lower_first(s: &str) -> String { let mut c = s.chars(); c.next().map(|f| f.to_lowercase().to_string() + c.as_str()).unwrap_or_default() }

pub(crate) fn describe_trigger(t: &crate::automations::Trigger, n: &Names) -> String {
    use crate::automations::Trigger as T;
    match t {
        T::Moved { column_id } => format!("When a task moves to {}", match column_id { Some(c) => n.column(c).unwrap_or("a deleted column").to_string(), None => "any column".into() }),
        T::Priority { priority } => format!("When priority changes to {}", priority.as_deref().map(cap).unwrap_or_else(|| "anything".into())),
        T::Created => "When a task is created".into(),
        T::Assigned => "When a task is assigned".into(),
        T::ChecklistCompleted => "When the checklist is completed".into(),
        T::BlockerAdded => "When a blocker is added".into(),
    }
}
pub(crate) fn describe_condition(x: &crate::automations::Condition, n: &Names) -> String {
    use crate::automations::Condition as C;
    match x {
        C::PriorityIs { priority } => format!("Priority is {}", cap(priority)),
        C::LabelHas { label } => format!("The task has label #{label}"),
        C::AssigneeIs { user_id } => match user_id { Some(u) => format!("Assigned to {}", n.user(u).unwrap_or("someone")), None => "Unassigned".into() },
        C::InColumn { column_id } => format!("Status is {}", n.column(column_id).unwrap_or("a deleted column")),
    }
}
pub(crate) fn describe_actions(a: &[crate::automations::Action], n: &Names) -> String {
    use crate::automations::Action as A;
    let one = |a: &A| match a {
        A::Assign { user_id } => format!("Assign {}", n.user(user_id).unwrap_or("someone")),
        A::SetPriority { priority } => format!("Set priority to {}", cap(priority)),
        A::MoveTo { column_id } => format!("Move to {}", n.column(column_id).unwrap_or("a deleted column")),
        A::Notify { to, user_id } => format!("Notify {}", match to.as_str() {
            "USER" => user_id.as_deref().and_then(|u| n.user(u)).unwrap_or("someone").to_string(),
            "ASSIGNEE" => "the assignee".into(), "CREATOR" => "the task creator".into(), _ => "the board owner".into(),
        }),
        A::AddLabel { label } => format!("Add label #{label}"),
        A::SetDueIn { days } => if *days == 0 { "Set due today".into() } else { format!("Set due in {days} day{}", if *days == 1 { "" } else { "s" }) },
        A::ClearBlocker => "Clear the blocker".into(),
        A::PostIn { channel_id } => format!("Post in #{}", n.channel(channel_id).unwrap_or("deleted-channel")),
    };
    a.iter().enumerate().map(|(i, x)| if i == 0 { one(x) } else { lower_first(&one(x)) }).collect::<Vec<_>>().join(", then ")
}

// ───────────── Read tools ─────────────

/// runRead(): allowed → parse → run.
pub async fn run_read(state: &Shared, t: &Tool, input: &Value, c: &Ctx) -> TR<Value> {
    if !t.is_read() || !allowed(t, c) { return Err(terr("Unknown or not permitted tool.")); }
    let db = &state.db;
    let empty = Map::new();
    let o = match input { Value::Object(o) => o, Value::Null => &empty, other => return Err(read_input(expected("", "object", Some(other)))) };
    let (uid, privileged) = (c.me.id.clone(), c.manager());
    let vis = crate::boards::VISIBLE;
    match t.name {
        "list_my_tasks" => {
            strict(o, &["filter"], "").map_err(read_input)?;
            let filter = opt_enum(o, "filter", "", &["open", "overdue", "due_this_week", "done_recently"]).map_err(read_input)?
                .ok_or_else(|| read_input(("".into(), "Invalid option: expected one of \"open\"|\"overdue\"|\"due_this_week\"|\"done_recently\"".into())))?;
            let today = start_today(c);
            let sql = format!(r#"with lastcol as (select distinct on ("boardId") "boardId", id from "Column" order by "boardId", position desc)
                select t.id, t.title, t.priority, t."dueDate", t."boardId", b.name, col.name,
                  (select count(*) from "ChecklistItem" x where x."taskId" = t.id), (select count(*) from "ChecklistItem" x where x."taskId" = t.id and x.done)
                from "Task" t join "Board" b on b.id = t."boardId" join "Column" col on col.id = t."columnId"
                where t."archivedAt" is null and t."assigneeId" = $1 and b."archivedAt" is null and {vis}
                  and (case when $3 = 'done_recently' then t."columnId" in (select id from lastcol) and t."updatedAt" >= $4
                            else t."columnId" not in (select id from lastcol) end)
                  and (case when $3 = 'overdue' then t."dueDate" < $5 when $3 = 'due_this_week' then t."dueDate" >= $5 and t."dueDate" < $6 else true end)
                order by t."dueDate" asc nulls last, t."updatedAt" desc limit {MAX_ROWS}"#);
            type Row = (String, String, String, Option<NaiveDateTime>, String, String, String, i64, i64);
            let rows: Vec<Row> = sqlx::query_as(&sql).bind(&uid).bind(privileged).bind(&filter).bind(c.now - Duration::days(14)).bind(today).bind(today + Duration::days(7)).fetch_all(db).await?;
            Ok(Value::Array(rows.into_iter().map(|r| json!({
                "id": r.0, "title": r.1, "board": r.5, "status": r.6, "priority": r.2.to_lowercase(), "due": day(r.3),
                "checklist": if r.7 > 0 { json!(format!("{}/{}", r.8, r.7)) } else { Value::Null }, "link": format!("/boards/{}?task={}", r.4, r.0),
            })).collect()))
        }
        "search_tasks" => {
            let q = req_str(o, "query", "", true, 2, 80).map_err(read_input)?;
            let sql = format!(r#"select t.id, t.title, t."dueDate", t."boardId", b.name, col.name, u.name
                from "Task" t join "Board" b on b.id = t."boardId" join "Column" col on col.id = t."columnId" left join "User" u on u.id = t."assigneeId"
                where t."archivedAt" is null and b."archivedAt" is null and {vis} and strpos(lower(t.title), lower($3)) > 0
                order by t."updatedAt" desc limit 20"#);
            type Row = (String, String, Option<NaiveDateTime>, String, String, String, Option<String>);
            let rows: Vec<Row> = sqlx::query_as(&sql).bind(&uid).bind(privileged).bind(&q).fetch_all(db).await?;
            Ok(Value::Array(rows.into_iter().map(|r| json!({ "id": r.0, "title": r.1, "board": r.4, "status": r.5, "assignee": r.6, "due": day(r.2), "link": format!("/boards/{}?task={}", r.3, r.0) })).collect()))
        }
        "get_hours" => {
            let ymd = |k: &str| -> TR<(String, chrono::NaiveDate)> {
                let s = req_str(o, k, "", false, 0, usize::MAX).map_err(read_input)?;
                let d = (s.len() == 10).then(|| chrono::NaiveDate::parse_from_str(&s, "%Y-%m-%d").ok()).flatten();
                d.map(|d| (s.clone(), d)).ok_or_else(|| terr("Invalid input: Use YYYY-MM-DD"))
            };
            let ((from_s, from_d), (to_s, to_d)) = (ymd("from")?, ymd("to")?);
            let person = opt_str(o, "person", "", false, 0, 80).map_err(read_input)?;
            let (from, to) = (crate::shared::local_midnight(from_d), crate::shared::local_midnight(to_d) + Duration::days(1));
            if to - from > Duration::days(400) || to <= from { return Ok(json!({ "error": "Pick a range of at most a year." })); }
            let people = scoped_people(state, c).await?;
            let p = person.as_deref().map(str::trim).unwrap_or("");
            let ids: Vec<String> = if p.is_empty() || ["me", "myself", "i"].contains(&p.to_lowercase().as_str()) { vec![uid.clone()] }
                else if ["team", "everyone", "all"].contains(&p.to_lowercase().as_str()) { people.iter().map(|x| x.0.clone()).collect() }
                else {
                    match match_person(&people, p) {
                        Some(m) => vec![m.0.clone()],
                        None => return Ok(json!({ "error": format!("You can only see hours for: {}.", people.iter().map(|x| x.1.as_str()).collect::<Vec<_>>().join(", ")) })),
                    }
                };
            type Row = (String, NaiveDateTime, Option<NaiveDateTime>, i32, bool, String, Option<String>);
            let rows: Vec<Row> = sqlx::query_as(r#"select e."userId", e."startedAt", e."endedAt", e."durationSec", e.billable, e.source, b.name
                from "TimeEntry" e left join "Task" t on t.id = e."taskId" left join "Board" b on b.id = t."boardId"
                where e."userId" = any($1) and e."startedAt" >= $2 and e."startedAt" < $3"#).bind(&ids).bind(from).bind(to).fetch_all(db).await?;
            let mut out = vec![];
            for id in &ids {
                let (mut total, mut billable, mut off) = (0i64, 0i64, 0i64);
                let mut boards: Vec<(String, i64)> = vec![];
                for e in rows.iter().filter(|e| &e.0 == id) {
                    let s = secs(c, e.1, e.2, e.3);
                    if e.5 == "LEAVE" { off += s; continue; }
                    total += s;
                    if e.4 { billable += s; }
                    let b = e.6.clone().unwrap_or_else(|| "No task".into());
                    match boards.iter_mut().find(|x| x.0 == b) { Some(x) => x.1 += s, None => boards.push((b, s)) }
                }
                boards.sort_by(|a, b| b.1.cmp(&a.1));
                let name = people.iter().find(|x| &x.0 == id).map(|x| x.1.clone()).unwrap_or_else(|| if *id == uid { c.me.name.clone() } else { "Unknown".into() });
                out.push(json!({
                    "person": name, "from": from_s, "to": to_s, "hours": hours(total), "billable_hours": hours(billable), "time_off_hours": hours(off),
                    "by_board": boards.into_iter().take(8).map(|(b, s)| json!({ "board": b, "hours": hours(s) })).collect::<Vec<_>>(),
                }));
            }
            Ok(Value::Array(out))
        }
        "get_timesheets" => {
            let cur = crate::shared::period_start(crate::shared::local_date(c.now));
            let mut own = vec![];
            for start in [cur - Duration::days(14), cur] {
                let weeks = [crate::shared::local_midnight(start), crate::shared::local_midnight(start + Duration::days(7))];
                let (a, b) = (weeks[0], crate::shared::local_midnight(start + Duration::days(14)));
                let sheets: Vec<(String, Option<String>)> = sqlx::query_as(r#"select status, "reviewNote" from "Timesheet" where "userId" = $1 and "weekStart" = any($2)"#)
                    .bind(&uid).bind(&weeks[..]).fetch_all(db).await?;
                let entries: Vec<(NaiveDateTime, Option<NaiveDateTime>, i32)> = sqlx::query_as(r#"select "startedAt", "endedAt", "durationSec" from "TimeEntry" where "userId" = $1 and "startedAt" >= $2 and "startedAt" < $3"#)
                    .bind(&uid).bind(a).bind(b).fetch_all(db).await?;
                let sec: i64 = entries.iter().map(|e| secs(c, e.0, e.1, e.2)).sum();
                let j = crate::times::period_json(start);
                let statuses: Vec<String> = sheets.iter().map(|s| s.0.clone()).collect();
                own.push(json!({
                    "period": format!("{} – {}", j["start"].as_str().unwrap_or(""), j["end"].as_str().unwrap_or("")), "pay_date": j["payDate"],
                    "status": crate::times::combine_status(&statuses).to_lowercase(), "hours": hours(sec), "note": sheets.iter().find_map(|s| s.1.clone()),
                }));
            }
            let reviewable = crate::times::reviewable_ids(state, &c.me).await?;
            let waiting: Vec<(NaiveDateTime, String)> = if reviewable.is_empty() { vec![] } else {
                sqlx::query_as(&format!(r#"select s."weekStart", u.name from "Timesheet" s join "User" u on u.id = s."userId" where s."userId" = any($1) and s.status = 'SUBMITTED' order by s."submittedAt" asc nulls last limit {MAX_ROWS}"#))
                    .bind(&reviewable).fetch_all(db).await?
            };
            Ok(json!({ "my_periods": own, "waiting_for_my_approval": waiting.into_iter().map(|w| json!({ "person": w.1, "week_of": day(Some(w.0)) })).collect::<Vec<_>>(), "link": "/timesheet" }))
        }
        "list_time_off" => {
            let people = scoped_people(state, c).await?;
            let ids: Vec<String> = people.iter().map(|x| x.0.clone()).collect();
            type Row = (String, String, NaiveDateTime, NaiveDateTime, f64, String);
            let rows: Vec<Row> = sqlx::query_as(&format!(r#"select "userId", type, "startDate", "endDate", days, status from "TimeOff" where "userId" = any($1) and status in ('PENDING', 'APPROVED') and "endDate" >= $2 order by "startDate" asc limit {MAX_ROWS}"#))
                .bind(&ids).bind(c.now - Duration::days(30)).fetch_all(db).await?;
            Ok(Value::Array(rows.into_iter().map(|r| json!({
                "person": people.iter().find(|x| x.0 == r.0).map(|x| x.1.clone()), "type": r.1.to_lowercase(), "from": day(Some(r.2)), "to": day(Some(r.3)), "days": jnum(r.4), "status": r.5.to_lowercase(),
            })).collect()))
        }
        "list_contracts" => {
            let status = opt_enum(o, "status", "", &["draft", "sent", "completed", "declined", "voided", "waiting_for_me", "all"]).map_err(read_input)?;
            let query = opt_str(o, "query", "", false, 0, 80).map_err(read_input)?.filter(|q| !q.is_empty());
            let exact = status.as_deref().filter(|s| !["all", "waiting_for_me"].contains(s)).map(str::to_uppercase);
            let waiting = status.as_deref() == Some("waiting_for_me");
            type Row = (String, String, String, NaiveDateTime, Option<NaiveDateTime>, Option<NaiveDateTime>, String);
            let rows: Vec<Row> = sqlx::query_as(&format!(r#"select c.id, c.title, c.status, c."createdAt", c."sentAt", c."completedAt", u.name
                from "Contract" c join "User" u on u.id = c."createdById"
                where ($2 or c."createdById" = $1 or exists (select 1 from "Signer" s where s."contractId" = c.id and s."userId" = $1))
                  and ($3::text is null or c.status = $3)
                  and (not $4 or (c.status = 'SENT' and exists (select 1 from "Signer" s where s."contractId" = c.id and s."userId" = $1 and s.status in ('PENDING', 'VIEWED'))))
                  and ($5::text is null or strpos(c.title, $5) > 0)
                order by c."createdAt" desc limit {MAX_ROWS}"#))
                .bind(&uid).bind(privileged).bind(&exact).bind(waiting).bind(&query).fetch_all(db).await?;
            let ids: Vec<String> = rows.iter().map(|r| r.0.clone()).collect();
            let signers: Vec<(String, String, String)> = sqlx::query_as(r#"select "contractId", name, status from "Signer" where "contractId" = any($1) order by "order", id"#).bind(&ids).fetch_all(db).await?;
            Ok(Value::Array(rows.into_iter().map(|r| {
                let mine: Vec<&(String, String, String)> = signers.iter().filter(|s| s.0 == r.0).collect();
                let waiting_on: Vec<&str> = if r.2 == "SENT" { mine.iter().filter(|s| s.2 != "SIGNED" && s.2 != "DECLINED").map(|s| s.1.as_str()).collect() } else { vec![] };
                json!({
                    "title": r.1, "status": r.2.to_lowercase(), "owner": r.6, "created": day(Some(r.3)), "sent": day(r.4), "completed": day(r.5),
                    "signed": format!("{}/{}", mine.iter().filter(|s| s.2 == "SIGNED").count(), mine.len()), "waiting_on": waiting_on, "link": format!("/contracts/{}", r.0),
                })
            }).collect()))
        }
        "list_invoices" => {
            let status = opt_enum(o, "status", "", &["draft", "sent", "overdue", "paid", "unpaid", "all"]).map_err(read_input)?.unwrap_or_else(|| "all".into());
            let client = opt_str(o, "client", "", false, 0, 80).map_err(read_input)?.filter(|q| !q.is_empty());
            if !c.see_pay() { return Ok(json!({ "error": "Not permitted" })); }
            type Row = (String, String, String, NaiveDateTime, NaiveDateTime, i32, String, Option<NaiveDateTime>, Option<String>, String);
            let rows: Vec<Row> = sqlx::query_as(r#"select i.id, i.number, i.status, i."issueDate", i."dueDate", i."totalCents", i.currency, i."paidAt", i."periodLabel", cl.name
                from "Invoice" i join "Client" cl on cl.id = i."clientId" where i.status <> 'VOID' and ($1::text is null or strpos(cl.name, $1) > 0)
                order by i."issueDate" desc limit 200"#).bind(&client).fetch_all(db).await?;
            let today = start_today(c);
            let shown = rows.into_iter().map(|r| { let d = if r.2 == "SENT" && r.4 < today { "OVERDUE".to_string() } else { r.2.clone() }; (r, d) })
                .filter(|(_, d)| status == "all" || if status == "unpaid" { d == "SENT" || d == "OVERDUE" } else { *d == status.to_uppercase() })
                .take(MAX_ROWS as usize);
            Ok(Value::Array(shown.map(|(r, d)| json!({
                "number": r.1, "client": r.9, "status": d.to_lowercase(), "total": format!("{} {:.2}", r.6, r.5 as f64 / 100.0), "issued": day(Some(r.3)), "due": day(Some(r.4)),
                "paid": day(r.7), "period": r.8, "link": format!("/finance/invoices/{}", r.0),
            })).collect()))
        }
        "list_boards" => {
            strict(o, &["query"], "").map_err(read_input)?;
            let query = opt_str(o, "query", "", true, 0, 80).map_err(read_input)?.filter(|q| !q.is_empty());
            let sql = format!(r#"select b.id, b.name, b."createdById", p.name from "Board" b left join "Board" p on p.id = b."parentBoardId"
                where b."archivedAt" is null and {vis} and ($3::text is null or strpos(lower(coalesce(p.name || ' ', '') || b.name), lower($3)) > 0) order by b.name asc limit {LIST_ROWS}"#);
            let rows: Vec<(String, String, String, Option<String>)> = sqlx::query_as(&sql).bind(&uid).bind(privileged).bind(&query).fetch_all(db).await?;
            let ids: Vec<String> = rows.iter().map(|r| r.0.clone()).collect();
            let cols: Vec<(String, String, String)> = sqlx::query_as(r#"select "boardId", id, name from "Column" where "boardId" = any($1) order by position asc"#).bind(&ids).fetch_all(db).await?;
            Ok(Value::Array(rows.into_iter().map(|b| json!({
                "id": b.0, "name": b.1, "parent": b.3.clone(), "holds_tasks": b.3.is_some(), "can_manage": b.2 == uid || privileged,
                "columns": cols.iter().filter(|x| x.0 == b.0).map(|x| json!({ "id": x.1, "name": x.2 })).collect::<Vec<_>>(), "link": format!("/boards/{}", b.0),
            })).collect()))
        }
        "list_people" => {
            strict(o, &[], "").map_err(read_input)?;
            let rows: Vec<(String, String, Option<String>)> = sqlx::query_as(&format!(r#"select id, name, title from "User" where active and role <> 'CLIENT' order by name asc limit {LIST_ROWS}"#)).fetch_all(db).await?;
            Ok(Value::Array(rows.into_iter().map(|u| json!({ "id": u.0, "name": u.1, "title": u.2 })).collect()))
        }
        "list_channels" => {
            strict(o, &[], "").map_err(read_input)?;
            let rows: Vec<(String, String)> = sqlx::query_as(&format!(r#"select ch.id, ch.name from "Channel" ch where not ch."isDirect" and ch."clientOrgId" is null
                and (not ch."isPrivate" or exists (select 1 from "ChannelMember" m where m."channelId" = ch.id and m."userId" = $1)) order by ch.name asc limit {LIST_ROWS}"#))
                .bind(&uid).fetch_all(db).await?;
            Ok(Value::Array(rows.into_iter().map(|r| json!({ "id": r.0, "name": r.1 })).collect()))
        }
        "list_automations" => {
            strict(o, &["board_id"], "").map_err(read_input)?;
            let board = req_str(o, "board_id", "", false, 1, 40).map_err(read_input)?;
            let b = crate::boards::load_board(state, &board).await.ok().flatten().ok_or_else(|| terr("Board not found"))?;
            if crate::boards::access(state, &c.me, &b).await? == crate::boards::Access::None { return Err(terr("Board not found")); }
            let rows: Vec<(String, String, bool, String, String, i32)> = sqlx::query_as(r#"select id, name, enabled, trigger, actions, runs from "BoardAutomation" where "boardId" = $1 order by "createdAt" asc limit 25"#)
                .bind(&board).fetch_all(db).await?;
            let names = Names::load(db, &board).await?;
            Ok(Value::Array(rows.into_iter().map(|a| {
                let t = serde_json::from_str::<crate::automations::Trigger>(&a.3).ok();
                let acts = serde_json::from_str::<Vec<crate::automations::Action>>(&a.4).ok();
                let (when, then) = match (t, acts) { (Some(t), Some(x)) => (describe_trigger(&t, &names), describe_actions(&x, &names)), _ => ("unknown".into(), "unknown".into()) };
                json!({ "id": a.0, "name": a.1, "enabled": a.2, "when": when, "then": then, "runs": a.5 })
            }).collect()))
        }
        "get_workspace_settings" => {
            strict(o, &[], "").map_err(read_input)?;
            let rules = crate::settings_workspace::approval_rules(db).await?;
            let time = crate::settings_workspace::time_rules(db).await?;
            let (name, tz, _) = crate::settings_account::company(db).await?;
            let modules: Map<String, Value> = crate::settings_workspace::MODULES.iter().map(|m| (m.0.to_string(), json!(c.on(m.0)))).collect();
            Ok(json!({
                "modules": modules,
                "approval_rules": { "approver": rules["approver"], "noManagerFallback": rules["noManagerFallback"], "overtime": rules["overtime"] },
                "time_rules": time, "company": { "name": name, "timezone": tz },
            }))
        }
        "list_contract_templates" => {
            strict(o, &[], "").map_err(read_input)?;
            let rows: Vec<(String, String, String, Option<String>, i32)> = sqlx::query_as(&format!(r#"select id, name, body, kind, version from "ContractTemplate" where "deletedAt" is null and status = 'PUBLISHED' order by name asc limit {LIST_ROWS}"#)).fetch_all(db).await?;
            let mut out = vec![];
            for t in rows {
                let clauses = template_clauses(db, &t.0).await?;
                let vars = crate::contract_text::input_variables(&crate::contract_text::compose_template(&t.1, &t.2, &clauses));
                out.push(json!({ "id": t.0, "name": t.1, "kind": t.3, "version": t.4, "variables": vars }));
            }
            Ok(Value::Array(out))
        }
        "list_clients" => {
            strict(o, &["query"], "").map_err(read_input)?;
            let query = opt_str(o, "query", "", true, 0, 80).map_err(read_input)?.filter(|q| !q.is_empty());
            let rows: Vec<(String, String, String, i32)> = sqlx::query_as(&format!(r#"select id, name, currency, "paymentTermsDays" from "Client" where ($1::text is null or strpos(name, $1) > 0) order by name asc limit {LIST_ROWS}"#))
                .bind(&query).fetch_all(db).await?;
            let ids: Vec<String> = rows.iter().map(|r| r.0.clone()).collect();
            let people: Vec<(String, String, String)> = sqlx::query_as(r#"select "clientId", name, email from "ClientContact" where "clientId" = any($1) order by id"#).bind(&ids).fetch_all(db).await?;
            Ok(Value::Array(rows.into_iter().map(|r| json!({
                "id": r.0, "name": r.1, "currency": r.2, "payment_terms_days": r.3,
                "people": people.iter().filter(|p| p.0 == r.0).map(|p| json!({ "name": p.1, "email": p.2 })).collect::<Vec<_>>(),
            })).collect()))
        }
        _ => Err(terr("Unknown or not permitted tool.")),
    }
}

/// A template's live library clauses in order: (title, body).
pub(crate) async fn template_clauses(db: &sqlx::PgPool, template: &str) -> TR<Vec<(String, String)>> {
    Ok(sqlx::query_as(r#"select cl.title, cl.body from "TemplateClause" tc join "ContractClause" cl on cl.id = tc."clauseId" where tc."templateId" = $1 and cl."archivedAt" is null order by tc."order" asc"#)
        .bind(template).fetch_all(db).await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_is_unique_and_has_schemas() {
        let mut names: Vec<&str> = TOOLS.iter().map(|t| t.name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), TOOLS.len());
        for t in TOOLS.iter() { assert_eq!(input_schema(t.name)["type"], "object", "{}", t.name); }
        assert_eq!(TOOLS.iter().filter(|t| t.is_read()).count(), 14);
    }

    #[test]
    fn zod_like_messages() {
        let o = json!({ "a": "x", "b": 3.5, "c": [1, 2, 3] });
        let o = o.as_object().unwrap();
        assert_eq!(req_str(o, "a", "", true, 2, 80).unwrap_err().1, "Too small: expected string to have >=2 characters");
        assert_eq!(req_str(o, "zz", "client", true, 1, 80).unwrap_err(), ("client.zz".to_string(), "Invalid input: expected string, received undefined".to_string()));
        assert_eq!(opt_int(o, "b", "", 0, 10).unwrap_err().1, "Invalid input: expected int, received number");
        assert_eq!(array(o, "c", "", 0, 2).unwrap_err().1, "Too big: expected array to have <=2 items");
        assert_eq!(strict(o, &["a", "b"], "").unwrap_err().1, "Unrecognized key: \"c\"");
        assert_eq!(email_of(&json!(" Ann@Example.COM "), "e").unwrap(), "ann@example.com");
        assert!(email_of(&json!("nope"), "e").is_err());
        assert_eq!(jnum(2.0), json!(2));
        assert_eq!(hours(5400), json!(1.5));
    }
}
