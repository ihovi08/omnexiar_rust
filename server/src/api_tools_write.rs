//! Write tools (src/lib/ai/tools/write.ts). `prepare` validates and describes the change and writes nothing;
//! `execute` runs only for a confirmed proposal (or an MCP call) through the app's own handlers, as the person.
use super::*;
use crate::automations::{Action, Condition, Trigger};
use axum::{body::Bytes, extract::{Path, State}, http::HeaderMap, Json};

pub const BOARD_COLORS: [&str; 7] = ["#6AA8F8", "#19EDF2", "#B8A6FF", "#3FD0F0", "#52E08A", "#FFB547", "#FF7A8A"];
const COLUMN_COLORS: [&str; 4] = ["#CCCCCC", "#6AA8F8", "#FFB547", "#52E08A"];
const OUTSIDE_EMAIL: &str = "This sends email to people outside your team.";
const FEE_KINDS: [&str; 4] = ["MILESTONES", "FIXED", "HOURLY", "RETAINER"];
const MODULE_KEYS: [&str; 6] = ["boards", "time", "contracts", "invoicing", "notes", "chat"];
const OVERTIME: [&str; 5] = ["daily", "weekly", "weekend", "flagLongTimers", "fixedPrice"];
const NOTIFY: [(&str, &str); 5] = [
    ("emailOn", "Email notifications"), ("desktopOn", "Desktop notifications"), ("dailyDigest", "Daily digest"),
    ("quietHours", "Quiet hours (18:00–08:00)"), ("muteWeekends", "Mute weekends"),
];
/// TIME_LABEL, and each rule's JSON type for the tool's schema.
const TIME: [(&str, &str, &str); 24] = [
    ("requireNote", "boolean", "description required"), ("billableDefault", "boolean", "billable by default"), ("flagAfterH", "integer", "flag entries after (h)"),
    ("idleCheck", "boolean", "idle check"), ("idleAfterMin", "integer", "idle after (min)"), ("weeklyGoalH", "number", "weekly goal (h)"),
    ("lockOlder", "boolean", "lock older entries"), ("lockOlderDays", "integer", "lock after (days)"), ("requireTags", "boolean", "tags required"),
    ("splitAtMidnight", "boolean", "split timers at midnight"), ("roundMode", "string", "rounding"), ("roundMin", "integer", "round to (min)"),
    ("roundEach", "boolean", "round each entry"), ("deepWork", "boolean", "deep work blocks"), ("deepBlockMin", "integer", "deep work block (min)"),
    ("deepBreakMin", "integer", "deep work break (min)"), ("deepLongBreakMin", "integer", "deep work long break (min)"), ("billableGoalPct", "integer", "billable share goal (%)"),
    ("remind", "boolean", "daily goal reminder"), ("remindAt", "string", "reminder time"), ("remindInApp", "boolean", "reminder in-app"),
    ("remindEmail", "boolean", "reminder email"), ("remindPush", "boolean", "reminder push"), ("tellManagers", "boolean", "tell managers about missing timesheets"),
];
pub fn time_change_props() -> Value {
    Value::Object(TIME.iter().map(|(k, t, _)| (k.to_string(), if *k == "roundMode" { json!({ "type": "string", "enum": ["off", "up", "down", "nearest"] }) } else { json!({ "type": t }) })).collect())
}
/// Intl.supportedValuesOf("currency"): the ISO 4217 codes in use.
const CURRENCIES: &str = "AED AFN ALL AMD ANG AOA ARS AUD AWG AZN BAM BBD BDT BGN BHD BIF BMD BND BOB BRL BSD BTN BWP BYN BZD CAD CDF CHF CLP CNY COP CRC CUC CUP CVE CZK DJF DKK DOP DZD EGP ERN ETB EUR FJD FKP GBP GEL GHS GIP GMD GNF GTQ GYD HKD HNL HTG HUF IDR ILS INR IQD IRR ISK JMD JOD JPY KES KGS KHR KMF KPW KRW KWD KYD KZT LAK LBP LKR LRD LSL LYD MAD MDL MGA MKD MMK MNT MOP MRU MUR MVR MWK MXN MYR MZN NAD NGN NIO NOK NPR NZD OMR PAB PEN PGK PHP PKR PLN PYG QAR RON RSD RUB RWF SAR SBD SCR SDG SEK SGD SHP SLE SLL SOS SRD SSP STN SVC SYP SZL THB TJS TMT TND TOP TRY TTD TWD TZS UAH UGX USD UYU UZS VES VND VUV WST XAF XCD XOF XPF YER ZAR ZMW ZWL";
fn valid_currency(c: &str) -> bool { c.len() == 3 && CURRENCIES.split(' ').any(|x| x == c) }

/// Proposal: { title, lines: [{ label, value }], warnings }.
pub(crate) struct Proposal { pub title: String, pub lines: Vec<(String, String)>, pub warnings: Vec<String> }
impl Proposal {
    pub fn json(&self) -> Value {
        json!({ "title": self.title, "lines": self.lines.iter().map(|(l, v)| json!({ "label": l, "value": v })).collect::<Vec<_>>(), "warnings": self.warnings })
    }
}
fn line(l: &str, v: impl Into<String>) -> (String, String) { (l.to_string(), v.into()) }
fn on_off(b: bool) -> &'static str { if b { "on" } else { "off" } }
fn words(s: &str) -> usize { s.split_whitespace().count() }
fn write_input(e: (String, String)) -> ToolErr {
    if e.0.is_empty() { terr(format!("Invalid input: {}", e.1)) } else { terr(format!("Invalid input: {}: {}", e.0, e.1)) }
}
/// The handler's JSON (its message is passed on as a ToolError by `?`).
fn val<T>(r: Result<Json<T>, ApiError>) -> TR<T> { Ok(r?.0) }
fn de<T: serde::de::DeserializeOwned>(v: Value) -> TR<Json<T>> { serde_json::from_value(v).map(Json).map_err(|_| terr("Invalid input")) }

// ───────────── Parsing (each tool's zod schema; the parsed input is what is stored and executed) ─────────────

fn parse(name: &str, raw: &Value) -> VR<Value> {
    let o = object(raw, "")?;
    let id = |o: &Map<String, Value>, k: &str, p: &str| req_str(o, k, p, true, 1, 40);
    let mut out = Map::new();
    let put = |out: &mut Map<String, Value>, k: &str, v: Option<Value>| { if let Some(v) = v { out.insert(k.into(), v); } };
    match name {
        "create_automation" => {
            out.insert("board_id".into(), json!(id(o, "board_id", "")?));
            out.insert("rule".into(), parse_rule(o.get("rule"))?);
        }
        "set_automation_enabled" => {
            out.insert("automation_id".into(), json!(id(o, "automation_id", "")?));
            out.insert("enabled".into(), json!(opt_bool(o, "enabled", "")?.ok_or_else(|| expected("enabled", "boolean", None))?));
        }
        "create_board_template" => {
            out.insert("name".into(), json!(req_str(o, "name", "", true, 1, 70)?));
            put(&mut out, "description", opt_str(o, "description", "", true, 0, 300)?.map(Value::from));
            put(&mut out, "color", opt_enum(o, "color", "", &BOARD_COLORS)?.map(Value::from));
            let cols = array(o, "columns", "", 2, 8)?.ok_or_else(|| expected("columns", "array", None))?;
            let mut names = vec![];
            for (i, c) in cols.iter().enumerate() {
                let p = format!("columns.{i}");
                names.push(req_str(object(c, &p)?, "name", &p, true, 1, 40)?);
            }
            let mut lower: Vec<String> = names.iter().map(|n| n.to_lowercase()).collect();
            lower.sort();
            lower.dedup();
            if lower.len() != names.len() { return Err(("columns".into(), "Column names must be different".into())); }
            out.insert("columns".into(), Value::Array(names.into_iter().map(|n| json!({ "name": n })).collect()));
        }
        "create_contract_template" => {
            out.insert("name".into(), json!(req_str(o, "name", "", true, 3, 120)?));
            out.insert("body".into(), json!(req_str(o, "body", "", true, 20, 100_000)?));
            put(&mut out, "kind", opt_enum(o, "kind", "", &crate::contract_text::KINDS)?.map(Value::from));
        }
        "create_note_template" => {
            out.insert("title".into(), json!(req_str(o, "title", "", true, 1, 180)?));
            out.insert("markdown".into(), json!(req_str(o, "markdown", "", false, 1, 60_000)?));
            put(&mut out, "space_id", opt_str(o, "space_id", "", true, 1, 40)?.map(Value::from));
        }
        "onboard_client" => {
            let c = object(o.get("client").unwrap_or(&Value::Null), "client").map_err(|_| expected("client", "object", o.get("client")))?;
            let mut client = Map::new();
            client.insert("name".into(), json!(req_str(c, "name", "client", true, 1, 80)?));
            if let Some(e) = c.get("billing_email") { client.insert("billing_email".into(), json!(email_of(e, "client.billing_email")?)); }
            put(&mut client, "billing_contact", opt_str(c, "billing_contact", "client", true, 0, 80)?.map(Value::from));
            put(&mut client, "currency", opt_str(c, "currency", "client", true, 3, 3)?.map(|s| Value::from(s.to_uppercase())));
            put(&mut client, "payment_terms_days", opt_int(c, "payment_terms_days", "client", 0, 120)?.map(Value::from));
            put(&mut client, "country", opt_str(c, "country", "client", true, 2, 2)?.map(|s| Value::from(s.to_uppercase())));
            out.insert("client".into(), Value::Object(client));
            let mut people = vec![];
            for (i, p) in array(o, "people", "", 0, 20)?.cloned().unwrap_or_default().iter().enumerate() {
                let path = format!("people.{i}");
                let po = object(p, &path)?;
                let mut x = Map::new();
                x.insert("name".into(), json!(req_str(po, "name", &path, true, 1, 80)?));
                x.insert("email".into(), json!(email_of(po.get("email").unwrap_or(&Value::Null), &join(&path, "email")).map_err(|e| if po.get("email").is_none() { expected(&join(&path, "email"), "string", None) } else { e })?));
                put(&mut x, "role", opt_str(po, "role", &path, true, 0, 80)?.map(Value::from));
                people.push(Value::Object(x));
            }
            if let Some(c) = o.get("contract") {
                let co = object(c, "contract")?;
                let contract = parse_contract(co, "contract", false)?;
                let have: Vec<&str> = people.iter().filter_map(|p| p["email"].as_str()).collect();
                for e in contract["signer_emails"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                    if !have.contains(&e) { return Err(("contract.signer_emails".into(), format!("{e} must also be listed in people"))); }
                }
                out.insert("contract".into(), contract);
            }
            out.insert("people".into(), Value::Array(people));
            put(&mut out, "invite_to_portal", opt_bool(o, "invite_to_portal", "")?.map(Value::from));
        }
        "create_contract_from_template" => {
            out.insert("client_id".into(), json!(id(o, "client_id", "")?));
            out.extend(parse_contract(o, "", true)?.as_object().cloned().unwrap_or_default());
        }
        "invite_client_people" => {
            out.insert("client_id".into(), json!(id(o, "client_id", "")?));
            if let Some(a) = array(o, "emails", "", 0, 20)? {
                out.insert("emails".into(), Value::Array(a.iter().enumerate().map(|(i, e)| email_of(e, &format!("emails.{i}")).map(Value::from)).collect::<VR<Vec<_>>>()?));
            }
        }
        "update_workspace_setting" => {
            let setting = opt_enum(o, "setting", "", &["module", "approval_rules", "time_rules", "company"])?.ok_or_else(|| ("setting".to_string(), "Invalid input".to_string()))?;
            out.insert("setting".into(), json!(setting));
            match setting.as_str() {
                "module" => {
                    out.insert("key".into(), json!(opt_enum(o, "key", "", &MODULE_KEYS)?.ok_or_else(|| ("key".to_string(), format!("Invalid option: expected one of {}", MODULE_KEYS.map(|k| format!("\"{k}\"")).join("|"))))?));
                    out.insert("on".into(), json!(opt_bool(o, "on", "")?.ok_or_else(|| expected("on", "boolean", None))?));
                }
                "approval_rules" => {
                    put(&mut out, "approver", opt_enum(o, "approver", "", &["MANAGER", "ADMIN"])?.map(Value::from));
                    if let Some(ov) = o.get("overtime") {
                        let ov = object(ov, "overtime")?;
                        let mut x = Map::new();
                        for k in OVERTIME { put(&mut x, k, opt_bool(ov, k, "overtime")?.map(Value::from)); }
                        out.insert("overtime".into(), Value::Object(x));
                    }
                    if !out.contains_key("approver") && out.get("overtime").and_then(Value::as_object).is_none_or(|m| m.is_empty()) {
                        return Err(("".into(), "Change at least one rule".into()));
                    }
                }
                "time_rules" => {
                    let ch = object(o.get("changes").unwrap_or(&Value::Null), "changes").map_err(|_| expected("changes", "object", o.get("changes")))?;
                    strict(ch, &TIME.map(|t| t.0), "changes")?;
                    for (k, v) in ch {
                        let want = TIME.iter().find(|t| t.0 == k).map(|t| t.1).unwrap_or("string");
                        let ok = match want { "boolean" => v.is_boolean(), "string" => v.is_string(), _ => v.is_number() };
                        if !ok { return Err(expected(&join("changes", k), if want == "integer" { "number" } else { want }, Some(v))); }
                    }
                    if ch.is_empty() { return Err(("".into(), "Change at least one rule".into())); }
                    out.insert("changes".into(), Value::Object(ch.clone()));
                }
                _ => {
                    put(&mut out, "name", opt_str(o, "name", "", true, 1, 120)?.map(Value::from));
                    put(&mut out, "timezone", opt_str(o, "timezone", "", true, 0, 64)?.map(Value::from));
                    if !out.contains_key("name") && !out.contains_key("timezone") { return Err(("".into(), "Change the name or the time zone".into())); }
                }
            }
        }
        "update_my_notification_settings" => {
            for (k, _) in NOTIFY { put(&mut out, k, opt_bool(o, k, "")?.map(Value::from)); }
            if out.is_empty() { return Err(("".into(), "Change at least one setting".into())); }
        }
        "create_tasks" | "update_task" => return super::tasks::parse(name, o),
        _ => return Err(("".into(), "Unknown tool".into())),
    }
    Ok(Value::Object(out))
}

/// The contract part shared by onboard_client.contract and create_contract_from_template.
fn parse_contract(o: &Map<String, Value>, p: &str, with_ids: bool) -> VR<Value> {
    let mut out = Map::new();
    let _ = with_ids;
    out.insert("template_id".into(), json!(req_str(o, "template_id", p, true, 1, 40)?));
    if let Some(t) = opt_str(o, "title", p, true, 3, 200)? { out.insert("title".into(), json!(t)); }
    let path = join(p, "signer_emails");
    let emails = array(o, "signer_emails", p, 1, 20)?.ok_or_else(|| expected(&path, "array", None))?;
    out.insert("signer_emails".into(), Value::Array(emails.iter().enumerate().map(|(i, e)| email_of(e, &format!("{path}.{i}")).map(Value::from)).collect::<VR<Vec<_>>>()?));
    if let Some(b) = opt_bool(o, "include_me", p)? { out.insert("include_me".into(), json!(b)); }
    if let Some(v) = o.get("variables") {
        let vp = join(p, "variables");
        let vo = object(v, &vp)?;
        if vo.len() > 40 { return Err((vp, "Up to 40 variables".into())); }
        for (k, x) in vo {
            match x { Value::String(s) if s.chars().count() <= 500 => {}, Value::String(_) => return Err((join(&vp, k), "Too big: expected string to have <=500 characters".into())), other => return Err(expected(&join(&vp, k), "string", Some(other))) }
        }
        out.insert("variables".into(), v.clone());
    }
    if let Some(b) = opt_bool(o, "send", p)? { out.insert("send".into(), json!(b)); }
    Ok(Value::Object(out))
}

/// RuleSchema: name 1–80, a trigger, ≤3 conditions, 1–5 actions, ids ≤40, labels without commas.
fn parse_rule(v: Option<&Value>) -> VR<Value> {
    let v = v.ok_or_else(|| expected("rule", "object", None))?;
    let o = object(v, "rule")?;
    let name = req_str(o, "name", "rule", true, 1, 80).map_err(|e| if e.1.starts_with("Too small") { (e.0, "Give the rule a name".into()) } else { e })?;
    let trigger: Trigger = serde_json::from_value(o.get("trigger").cloned().unwrap_or(Value::Null)).map_err(|_| ("rule.trigger".to_string(), "Invalid input".to_string()))?;
    let mut conditions: Vec<Condition> = serde_json::from_value(o.get("conditions").cloned().unwrap_or(json!([]))).map_err(|_| ("rule.conditions".to_string(), "Invalid input".to_string()))?;
    let mut actions: Vec<Action> = serde_json::from_value(o.get("actions").cloned().unwrap_or(Value::Null)).map_err(|_| ("rule.actions".to_string(), "Invalid input".to_string()))?;
    if conditions.len() > 3 { return Err(("rule.conditions".into(), "Too big: expected array to have <=3 items".into())); }
    if actions.is_empty() { return Err(("rule.actions".into(), "Add at least one action".into())); }
    if actions.len() > 5 { return Err(("rule.actions".into(), "Too big: expected array to have <=5 items".into())); }
    for a in actions.iter_mut() {
        if let Action::AddLabel { label } = a { *label = label.trim().to_string(); if label.contains(',') { return Err(("rule.actions".into(), "Labels can't contain commas".into())); } }
    }
    for c in conditions.iter_mut() { if let Condition::LabelHas { label } = c { *label = label.trim().to_string(); } }
    if !crate::automations::valid(&trigger, &conditions, &actions) { return Err(("rule".into(), "Check the rule and try again".into())); }
    Ok(json!({ "name": name, "trigger": trigger, "conditions": conditions, "actions": actions }))
}

// ───────────── Shared checks ─────────────

/// assertCanManageBoard(): the board exists, this person can open it, and they own it or are a manager.
async fn can_manage_board(state: &Shared, c: &Ctx, board: &str) -> TR<(String, String)> {
    let b = crate::boards::load_board(state, board).await.ok().flatten().ok_or_else(|| terr("Board not found"))?;
    if crate::boards::access(state, &c.me, &b).await? == crate::boards::Access::None { return Err(terr("Board not found")); }
    if b.created_by_id != c.me.id && !c.manager() { return Err(terr("Only the board owner or a manager can add automations to this board.")); }
    Ok((b.id, b.name))
}

struct Draft { template_id: String, template_name: String, body: String, title: String, missing: Vec<String>, kind: Option<String> }
/// contractDraft(): compose the published template and fill the automatic and given variables. Reads only.
async fn contract_draft(state: &Shared, template: &str, title: Option<&str>, signers: &[(String, String)], vars: Option<&Value>, client_name: &str) -> TR<Draft> {
    let db = &state.db;
    let t: Option<(String, String, String, Option<String>)> = sqlx::query_as(r#"select id, name, body, kind from "ContractTemplate" where id = $1 and "deletedAt" is null and status = 'PUBLISHED'"#)
        .bind(template).fetch_optional(db).await?;
    let (tid, tname, tbody, kind) = t.ok_or_else(|| terr("Pick a published template from list_contract_templates."))?;
    let clauses = template_clauses(db, &tid).await?;
    let mut values: Vec<(String, String)> = vars.and_then(Value::as_object).map(|m| m.iter().map(|(k, v)| (k.clone(), v.as_str().unwrap_or("").to_string())).collect()).unwrap_or_default();
    let first = signers.first().cloned().unwrap_or_default();
    values.retain(|(k, _)| !crate::contract_text::AUTO_VARS.contains(&k.as_str()));
    values.extend([
        ("today".into(), crate::contracts::editor::today_label()), ("company.name".into(), crate::contracts::editor::company_name(db).await?),
        ("signer.name".into(), first.0), ("signer.email".into(), first.1),
    ]);
    let body = crate::contract_text::fill_variables(&crate::contract_text::compose_template(&tname, &tbody, &clauses), &values);
    let title = title.map(str::to_string).unwrap_or_else(|| format!("{tname} — {client_name}"));
    let missing = crate::contract_text::template_variables(&format!("{title}\n{body}"));
    Ok(Draft { template_id: tid, template_name: tname, body, title, missing, kind })
}
fn fee_kind(d: &Draft) -> bool { d.kind.as_deref().is_some_and(|k| FEE_KINDS.contains(&k)) }
/// Send only when nothing is missing and the template needs no fee schedule; otherwise it stays a draft.
fn send_verdict(send: bool, d: &Draft) -> bool { send && d.missing.is_empty() && !fee_kind(d) }
fn draft_warning(missing: &[String]) -> String {
    format!("The contract will be saved as a draft: fill in {} and its fee schedule in the editor before sending.", if missing.is_empty() { "the details".to_string() } else { missing.join(", ") })
}

fn onboard_signers(i: &Value, c: &Ctx) -> Vec<(String, String)> {
    let people = i["people"].as_array().cloned().unwrap_or_default();
    let mut out: Vec<(String, String)> = i["contract"]["signer_emails"].as_array().into_iter().flatten().filter_map(Value::as_str)
        .map(|e| (people.iter().find(|p| p["email"] == e).and_then(|p| p["name"].as_str()).unwrap_or("").to_string(), e.to_string())).collect();
    if i["contract"]["include_me"] == true { out.push((c.me.name.clone(), c.email.clone())); }
    out
}
async fn client_signers(state: &Shared, i: &Value, c: &Ctx) -> TR<(String, String, Vec<(String, String)>)> {
    let cid = i["client_id"].as_str().unwrap_or("");
    let client: Option<(String, String)> = sqlx::query_as(r#"select id, name from "Client" where id = $1"#).bind(cid).fetch_optional(&state.db).await?;
    let (id, name) = client.ok_or_else(|| terr("Client not found. Use an id from list_clients."))?;
    let contacts: Vec<(String, String)> = sqlx::query_as(r#"select name, email from "ClientContact" where "clientId" = $1"#).bind(&id).fetch_all(&state.db).await?;
    let mut signers = vec![];
    for e in i["signer_emails"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        let p = contacts.iter().find(|x| x.1.to_lowercase() == e).ok_or_else(|| terr(format!("{e} is not one of {name}'s people. Add them to the client first.")))?;
        signers.push((p.0.clone(), e.to_string()));
    }
    if i["include_me"] == true { signers.push((c.me.name.clone(), c.email.clone())); }
    Ok((id, name, signers))
}

async fn current_notify(db: &sqlx::PgPool, uid: &str) -> TR<Map<String, Value>> {
    let r: Option<(bool, bool, bool, bool, bool)> = sqlx::query_as(r#"select "emailOn", "desktopOn", "dailyDigest", "quietHours", "muteWeekends" from "NotificationSettings" where "userId" = $1"#)
        .bind(uid).fetch_optional(db).await?;
    let (a, b, cc, d, e) = r.unwrap_or((true, true, false, false, false));
    Ok([("emailOn", a), ("desktopOn", b), ("dailyDigest", cc), ("quietHours", d), ("muteWeekends", e)].into_iter().map(|(k, v)| (k.to_string(), json!(v))).collect())
}
fn module_label(key: &str) -> &'static str { crate::settings_workspace::MODULES.iter().find(|m| m.0 == key).map(|m| m.1).unwrap_or("Module") }
fn approver_label(a: &Value) -> &'static str { if a == "ADMIN" { "Owners only" } else { "Line manager" } }
fn merged_rules(cur: &Value, i: &Value) -> Value {
    let mut next = cur.clone();
    if let Some(a) = i.get("approver") { next["approver"] = a.clone(); }
    if let Some(ov) = i.get("overtime").and_then(Value::as_object) { for (k, v) in ov { next["overtime"][k] = v.clone(); } }
    next
}
fn js_text(v: &Value) -> String { match v { Value::String(s) => s.clone(), Value::Number(_) => crate::settings_workspace::js_num(v), other => other.to_string() } }

// ───────────── prepare / execute ─────────────

/// allowed → parse → adjust → prepare. Writes nothing. Returns the input to store and the proposal.
pub async fn prepare_write(state: &Shared, t: &Tool, raw: &Value, c: &Ctx) -> TR<(Value, Value)> {
    if t.is_read() || !allowed(t, c) { return Err(terr("Unknown or not permitted tool.")); }
    let mut i = parse(t.name, raw).map_err(write_input)?;
    let db = &state.db;
    // adjust(): a "send" that can't be sent yet becomes a draft before the person sees it.
    if t.name == "onboard_client" && i["contract"]["send"] == true {
        let d = contract_draft(state, i["contract"]["template_id"].as_str().unwrap_or(""), i["contract"]["title"].as_str(), &onboard_signers(&i, c), i["contract"].get("variables"), i["client"]["name"].as_str().unwrap_or("")).await?;
        if !send_verdict(true, &d) { i["contract"]["send"] = json!(false); }
    }
    if t.name == "create_contract_from_template" && i["send"] == true {
        let (_, cname, signers) = client_signers(state, &i, c).await?;
        let d = contract_draft(state, i["template_id"].as_str().unwrap_or(""), i["title"].as_str(), &signers, i.get("variables"), &cname).await?;
        if !send_verdict(true, &d) { i["send"] = json!(false); }
    }
    let p = match t.name {
        "create_automation" => {
            let board = i["board_id"].as_str().unwrap_or("").to_string();
            let (_, bname) = can_manage_board(state, c, &board).await?;
            let rule: Rule = serde_json::from_value(i["rule"].clone()).map_err(|_| terr("Invalid input"))?;
            let names = Names::load(db, &board).await?;
            let mut cols: Vec<&str> = vec![];
            if let Trigger::Moved { column_id: Some(x) } = &rule.trigger { cols.push(x); }
            for x in &rule.conditions { if let Condition::InColumn { column_id } = x { cols.push(column_id); } }
            for a in &rule.actions { if let Action::MoveTo { column_id } = a { cols.push(column_id); } }
            if cols.iter().any(|x| names.column(x).is_none()) { return Err(terr("Use column ids from list_boards for this board.")); }
            let mut users: Vec<String> = vec![];
            for x in &rule.conditions { if let Condition::AssigneeIs { user_id: Some(u) } = x { users.push(u.clone()); } }
            for a in &rule.actions {
                match a { Action::Assign { user_id } => users.push(user_id.clone()), Action::Notify { to, user_id } if to == "USER" => users.push(user_id.clone().unwrap_or_default()), _ => {} }
            }
            if users.iter().any(|u| names.user(u).is_none()) { return Err(terr("Use person ids from list_people.")); }
            for a in &rule.actions { if let Action::PostIn { channel_id } = a { if names.channel(channel_id).is_none() { return Err(terr("Use channel ids from list_channels.")); } } }
            let mut lines = vec![line("When", describe_trigger(&rule.trigger, &names))];
            for x in &rule.conditions { lines.push(line("If", describe_condition(x, &names))); }
            lines.push(line("Then", describe_actions(&rule.actions, &names)));
            Proposal { title: format!("Add automation “{}” to {bname}", rule.name), lines, warnings: vec![] }
        }
        "set_automation_enabled" => {
            let enabled = i["enabled"] == true;
            let a: Option<(String, bool, String, String)> = sqlx::query_as(r#"select a.name, a.enabled, a."boardId", b.name from "BoardAutomation" a join "Board" b on b.id = a."boardId" where a.id = $1"#)
                .bind(i["automation_id"].as_str().unwrap_or("")).fetch_optional(db).await?;
            let (name, cur, board, bname) = a.ok_or_else(|| terr("Automation not found"))?;
            can_manage_board(state, c, &board).await?;
            if cur == enabled { return Err(terr(format!("That automation is already {}.", on_off(enabled)))); }
            Proposal { title: format!("Turn {} automation “{name}” on {bname}", on_off(enabled)), lines: vec![line("Now", if enabled { "Off → on" } else { "On → off" })], warnings: vec![] }
        }
        "create_board_template" => Proposal {
            title: format!("Create board template “{} — template”", i["name"].as_str().unwrap_or("")),
            lines: vec![line("Columns", i["columns"].as_array().into_iter().flatten().filter_map(|x| x["name"].as_str()).collect::<Vec<_>>().join(" → "))],
            warnings: vec![],
        },
        "create_contract_template" => {
            let body = i["body"].as_str().unwrap_or("");
            let vars = crate::contract_text::input_variables(body);
            Proposal {
                title: format!("Create contract template “{}” (draft)", i["name"].as_str().unwrap_or("")),
                lines: vec![
                    line("Sections", body.split('\n').filter(|l| l.starts_with("## ")).count().to_string()),
                    line("Variables", if vars.is_empty() { "none".to_string() } else { vars.join(", ") }),
                    line("Length", format!("{} words", words(body))),
                ],
                warnings: vec!["Saved as a draft. An owner reviews and publishes it under Contracts → Templates.".into()],
            }
        }
        "create_note_template" => {
            let mut place = "Your private pages".to_string();
            if let Some(s) = i["space_id"].as_str() {
                place = crate::notes::editable_space_name(state, &c.me, s).await.map_err(|_| terr("You can't add pages to that space."))?;
                if place.is_empty() { place = "A shared space".into(); }
            }
            Proposal { title: format!("Create note “{}”", i["title"].as_str().unwrap_or("")), lines: vec![line("Where", place), line("Length", format!("{} words", words(i["markdown"].as_str().unwrap_or(""))))], warnings: vec![] }
        }
        "onboard_client" => {
            let name = i["client"]["name"].as_str().unwrap_or("").to_string();
            let taken: Option<String> = sqlx::query_scalar(r#"select id from "Client" where name = $1"#).bind(&name).fetch_optional(db).await?;
            if taken.is_some() { return Err(terr(format!("A client named “{name}” already exists."))); }
            let currency = match i["client"]["currency"].as_str() { Some(c) => c.to_string(), None => crate::settings_account::company(db).await?.2 };
            if !valid_currency(&currency) { return Err(terr("Unknown currency code.")); }
            let terms = i["client"]["payment_terms_days"].as_i64().unwrap_or(14);
            let people = i["people"].as_array().cloned().unwrap_or_default();
            let mut lines = vec![
                line("Client", format!("{name} · {currency} · pay within {terms} days{}", i["client"]["billing_email"].as_str().map(|e| format!(" · {e}")).unwrap_or_default())),
                line("People", if people.is_empty() { "none".to_string() } else { people.iter().map(|p| format!("{} <{}>", p["name"].as_str().unwrap_or(""), p["email"].as_str().unwrap_or(""))).collect::<Vec<_>>().join(", ") }),
            ];
            let mut warnings: Vec<String> = vec![];
            if i.get("contract").is_some() {
                if !c.owner() { return Err(terr("Only owners can create contracts. Remove the contract step.")); }
                let signers = onboard_signers(&i, c);
                let d = contract_draft(state, i["contract"]["template_id"].as_str().unwrap_or(""), i["contract"]["title"].as_str(), &signers, i["contract"].get("variables"), &name).await?;
                let send = send_verdict(i["contract"]["send"] == true, &d);
                lines.push(line("Contract", format!("{} · signers: {} · {}", d.template_name, signers.iter().map(|s| s.0.as_str()).collect::<Vec<_>>().join(", "), if send { "send for signature" } else { "save as draft" })));
                if !send && (!d.missing.is_empty() || fee_kind(&d)) { warnings.push(draft_warning(&d.missing)); }
                if send { warnings.push(OUTSIDE_EMAIL.into()); }
            }
            let invite = i["invite_to_portal"] == true && !people.is_empty();
            lines.push(line("Portal invites", if invite { format!("Email an invitation to {} {}", people.len(), if people.len() == 1 { "person" } else { "people" }) } else { "No".into() }));
            if invite && !warnings.iter().any(|w| w == OUTSIDE_EMAIL) { warnings.push(OUTSIDE_EMAIL.into()); }
            Proposal { title: format!("Onboard client “{name}”"), lines, warnings }
        }
        "create_contract_from_template" => {
            let (_, cname, signers) = client_signers(state, &i, c).await?;
            let d = contract_draft(state, i["template_id"].as_str().unwrap_or(""), i["title"].as_str(), &signers, i.get("variables"), &cname).await?;
            let send = send_verdict(i["send"] == true, &d);
            let mut warnings = vec![];
            if !send && (!d.missing.is_empty() || fee_kind(&d)) { warnings.push(draft_warning(&d.missing)); }
            if send { warnings.push(OUTSIDE_EMAIL.to_string()); }
            Proposal {
                title: format!("Create contract “{}”", d.title),
                lines: vec![
                    line("Client", cname), line("Template", d.template_name),
                    line("Signers", signers.iter().map(|s| format!("{} <{}>", s.0, s.1)).collect::<Vec<_>>().join(", ")),
                    line("Then", if send { "Send for signature" } else { "Save as draft" }),
                ],
                warnings,
            }
        }
        "invite_client_people" => {
            let client: Option<String> = sqlx::query_scalar(r#"select name from "Client" where id = $1"#).bind(i["client_id"].as_str().unwrap_or("")).fetch_optional(db).await?;
            let name = client.ok_or_else(|| terr("Client not found. Use an id from list_clients."))?;
            let contacts: Vec<(String, String)> = sqlx::query_as(r#"select name, email from "ClientContact" where "clientId" = $1"#).bind(i["client_id"].as_str().unwrap_or("")).fetch_all(db).await?;
            let want: Option<Vec<&str>> = i["emails"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect());
            let who: Vec<&(String, String)> = contacts.iter().filter(|p| want.as_ref().is_none_or(|w| w.contains(&p.1.to_lowercase().as_str()))).collect();
            if who.is_empty() { return Err(terr(format!("{name} has no matching people. Add them to the client first."))); }
            Proposal {
                title: format!("Invite {} {} at {name} to the portal", who.len(), if who.len() == 1 { "person" } else { "people" }),
                lines: vec![line("People", who.iter().map(|p| format!("{} <{}>", p.0, p.1)).collect::<Vec<_>>().join(", "))],
                warnings: vec![OUTSIDE_EMAIL.into()],
            }
        }
        "update_workspace_setting" => prepare_setting(state, &i, c).await?,
        "create_tasks" | "update_task" => super::tasks::prepare(state, t.name, &i, c).await?,
        "update_my_notification_settings" => {
            let cur = current_notify(db, &c.me.id).await?;
            let lines: Vec<(String, String)> = NOTIFY.iter().filter(|(k, _)| i.get(*k).is_some_and(|v| Some(v) != cur.get(*k)))
                .map(|(k, l)| line(l, format!("{} → {}", on_off(cur[*k] == true), on_off(i[*k] == true)))).collect();
            if lines.is_empty() { return Err(terr("That's already how it is set.")); }
            Proposal { title: "Change your notification settings".into(), lines, warnings: vec![] }
        }
        _ => return Err(terr("Unknown or not permitted tool.")),
    };
    Ok((i, p.json()))
}

async fn prepare_setting(state: &Shared, i: &Value, c: &Ctx) -> TR<Proposal> {
    let db = &state.db;
    let mut lines = vec![];
    let mut warnings = vec![];
    let title = match i["setting"].as_str().unwrap_or("") {
        "module" => {
            let (key, on) = (i["key"].as_str().unwrap_or(""), i["on"] == true);
            let cur = c.on(key);
            if cur == on { return Err(terr("That's already how it is set.")); }
            let label = module_label(key);
            lines.push(line(label, format!("{} → {}", on_off(cur), on_off(on))));
            if !on { warnings.push(format!("{label} disappears for everyone until it is switched back on.")); }
            format!("Switch {label} {} for everyone", on_off(on))
        }
        "approval_rules" => {
            let cur = crate::settings_workspace::approval_rules(db).await?;
            let next = merged_rules(&cur, i);
            if next["approver"] != cur["approver"] { lines.push(line("Approver", format!("{} → {}", approver_label(&cur["approver"]), approver_label(&next["approver"])))); }
            for k in OVERTIME {
                if next["overtime"][k] != cur["overtime"][k] { lines.push(line(&format!("{k} overtime"), format!("{} → {}", on_off(cur["overtime"][k] == true), on_off(next["overtime"][k] == true)))); }
            }
            if lines.is_empty() { return Err(terr("That's already how it is set.")); }
            "Change timesheet approval rules".into()
        }
        "time_rules" => {
            let cur = crate::settings_workspace::time_rules(db).await?;
            let mut merged = cur.clone();
            for (k, v) in i["changes"].as_object().into_iter().flatten() { merged.insert(k.clone(), v.clone()); }
            let next = crate::settings_workspace::parse_time_rules(&Value::Object(merged), true).ok_or_else(|| terr("Invalid value: check the time tracking rules (see get_workspace_settings)."))?;
            for (k, _, label) in TIME {
                let (a, b) = (cur.get(k).cloned().unwrap_or(Value::Null), next.get(k).cloned().unwrap_or(Value::Null));
                if a.as_f64().zip(b.as_f64()).map(|(x, y)| x != y).unwrap_or(a != b) { lines.push(line(label, format!("{} → {}", js_text(&a), js_text(&b)))); }
            }
            if lines.is_empty() { return Err(terr("That's already how it is set.")); }
            "Change time tracking rules".into()
        }
        _ => {
            let (cname, ctz, _) = crate::settings_account::company(db).await?;
            let name = i["name"].as_str().map(str::to_string).unwrap_or_else(|| cname.clone());
            let tz = match i["timezone"].as_str() { None => ctz.clone(), Some(z) => crate::settings_account::canonical_zone(z).ok_or_else(|| terr("Unknown time zone. Use an IANA name such as Europe/London."))? };
            if name != cname { lines.push(line("Company name", format!("{cname} → {name}"))); }
            if tz != ctz { lines.push(line("Time zone", format!("{ctz} → {tz}"))); }
            if lines.is_empty() { return Err(terr("That's already how it is set.")); }
            "Change company settings".into()
        }
    };
    Ok(Proposal { title, lines, warnings })
}

#[derive(serde::Deserialize, serde::Serialize)]
pub(crate) struct Rule { pub name: String, pub trigger: Trigger, #[serde(default)] pub conditions: Vec<Condition>, pub actions: Vec<Action> }

/// allowed → parse of the stored input → the change, through the app's own handlers. Returns (message, href).
pub async fn execute_write(state: &Shared, t: &Tool, input: &Value, c: &Ctx) -> TR<(String, Option<String>)> {
    if t.is_read() || !allowed(t, c) { return Err(terr("Unknown or not permitted tool.")); }
    let i = parse(t.name, input).map_err(write_input)?;
    let (st, me, db) = (|| State(state.clone()), || c.me.clone(), &state.db);
    let s = |k: &str| i[k].as_str().unwrap_or("").to_string();
    match t.name {
        "create_automation" => {
            let board = s("board_id");
            let bname: Option<String> = sqlx::query_scalar(r#"select name from "Board" where id = $1"#).bind(&board).fetch_optional(db).await?;
            val(crate::settings::save_automation(st(), me(), Path(board.clone()), Bytes::from(json!({ "rule": i["rule"] }).to_string())).await)?;
            Ok((format!("Automation “{}” added to {}.", i["rule"]["name"].as_str().unwrap_or(""), bname.unwrap_or_else(|| "the board".into())), Some(format!("/boards/{board}/automations"))))
        }
        "set_automation_enabled" => {
            let id = s("automation_id");
            let enabled = i["enabled"] == true;
            let a: Option<(String, String)> = sqlx::query_as(r#"select name, "boardId" from "BoardAutomation" where id = $1"#).bind(&id).fetch_optional(db).await?;
            val(crate::settings::set_automation_enabled(st(), me(), Path(id), Bytes::from(json!({ "enabled": enabled }).to_string())).await)?;
            Ok((format!("Automation “{}” is {}.", a.as_ref().map(|a| a.0.as_str()).unwrap_or(""), on_off(enabled)), a.map(|a| format!("/boards/{}/automations", a.1))))
        }
        "create_board_template" => {
            // createBoardWithColumns(): an ordinary top-level board with these columns.
            let name: String = format!("{} — template", s("name")).chars().take(80).collect();
            let id = util::new_id();
            let mut tx = db.begin().await?;
            sqlx::query(r#"insert into "Board" (id, name, description, color, "createdById", "createdAt", position) values ($1, $2, $3, $4, $5, $6, 0)"#)
                .bind(&id).bind(&name).bind(i["description"].as_str().filter(|d| !d.is_empty())).bind(i["color"].as_str().unwrap_or("#6AA8F8")).bind(&c.me.id).bind(util::now())
                .execute(&mut *tx).await?;
            for (n, col) in i["columns"].as_array().into_iter().flatten().enumerate() {
                sqlx::query(r#"insert into "Column" (id, "boardId", name, position, color) values ($1, $2, $3, $4, $5)"#)
                    .bind(util::new_id()).bind(&id).bind(col["name"].as_str().unwrap_or("")).bind(n as i32).bind(COLUMN_COLORS.get(n).copied().unwrap_or("#CCCCCC"))
                    .execute(&mut *tx).await?;
            }
            tx.commit().await?;
            Ok((format!("Board template “{}” created.", name), Some(format!("/boards/{id}"))))
        }
        "create_contract_template" => {
            val(crate::contracts::templates::save(st(), me(), de(json!({ "id": null, "name": i["name"], "body": i["body"], "kind": i.get("kind") }))?).await)?;
            Ok((format!("Contract template “{}” saved as a draft.", s("name")), Some("/contracts/templates".into())))
        }
        "create_note_template" => {
            let title = s("title");
            let r = val(crate::notes::import(st(), me(), de(json!({ "spaceId": i.get("space_id"), "filename": format!("{}.md", title.replace(['\\', '/'], "-")), "text": format!("# {title}\n\n{}", s("markdown")) }))?).await)?;
            Ok((format!("Note “{title}” created."), Some(format!("/notes/p/{}", r["id"].as_str().unwrap_or("")))))
        }
        "onboard_client" => execute_onboard(state, &i, c).await,
        "create_contract_from_template" => {
            let (_, cname, signers) = client_signers(state, &i, c).await?;
            let d = contract_draft(state, &s("template_id"), i["title"].as_str(), &signers, i.get("variables"), &cname).await?;
            let saved = save_contract(state, c, &d, &signers).await?;
            let send = send_verdict(i["send"] == true, &d);
            if send { val(crate::contracts::send(st(), me(), HeaderMap::new(), Path(saved.clone())).await)?; }
            Ok((if send { format!("Contract “{}” sent for signature.", d.title) } else { format!("Contract “{}” saved as a draft.", d.title) }, Some(format!("/contracts/{saved}"))))
        }
        "invite_client_people" => {
            let cid = s("client_id");
            let r = val(crate::clients::actions::invite_people(st(), me(), Path(cid.clone()), de(json!({ "emails": i.get("emails") }))?).await)?;
            Ok((r["ok"].as_str().unwrap_or("Invitations sent.").to_string(), Some(format!("/team/clients?client={cid}"))))
        }
        "update_workspace_setting" => match s("setting").as_str() {
            "module" => {
                val(crate::settings_workspace::set_module(st(), me(), de(json!({ "key": i["key"], "on": i["on"] }))?).await)?;
                Ok((format!("{} is {} for everyone.", module_label(&s("key")), on_off(i["on"] == true)), Some("/settings/modules".into())))
            }
            "approval_rules" => {
                // The overtime pay multiples go back exactly as stored: this tool cannot change them.
                let merged = merged_rules(&crate::settings_workspace::approval_rules(db).await?, &i);
                val(crate::settings_workspace::save_approvals(st(), me(), Json(merged)).await)?;
                Ok(("Approval rules saved.".into(), Some("/settings/approvals".into())))
            }
            "time_rules" => {
                let mut merged = crate::settings_workspace::time_rules(db).await?;
                for (k, v) in i["changes"].as_object().into_iter().flatten() { merged.insert(k.clone(), v.clone()); }
                val(crate::settings_workspace::save_time_rules(st(), me(), Json(Value::Object(merged))).await)?;
                Ok(("Time tracking rules saved.".into(), Some("/settings/time-tracking".into())))
            }
            _ => {
                let (cname, ctz, ccur) = crate::settings_account::company(db).await?;
                let body = json!({ "name": i["name"].as_str().unwrap_or(&cname), "timezone": i["timezone"].as_str().unwrap_or(&ctz), "currency": ccur });
                val(crate::settings_account::save_company(st(), me(), de(body)?).await)?;
                Ok(("Company settings saved.".into(), Some("/settings".into())))
            }
        },
        "update_my_notification_settings" => {
            let mut merged = current_notify(db, &c.me.id).await?;
            for (k, _) in NOTIFY { if let Some(v) = i.get(k) { merged.insert(k.into(), v.clone()); } }
            val(crate::settings_account::save_notifications(st(), me(), de(json!({ "prefs": {}, "settings": merged }))?).await)?;
            Ok(("Notification settings saved.".into(), Some("/settings/notifications".into())))
        }
        "create_tasks" | "update_task" => super::tasks::execute(state, t.name, &i, c).await,
        _ => Err(terr("Unknown or not permitted tool.")),
    }
}

async fn save_contract(state: &Shared, c: &Ctx, d: &Draft, signers: &[(String, String)]) -> TR<String> {
    let body = json!({
        "title": d.title, "body": d.body, "sequential": false, "templateId": d.template_id,
        "signers": signers.iter().map(|s| json!({ "name": s.0, "email": s.1 })).collect::<Vec<_>>(),
    });
    let r = val(crate::contracts::editor::save(State(state.clone()), c.me.clone(), HeaderMap::new(), de(body)?).await)?;
    r["id"].as_str().map(str::to_string).ok_or_else(|| terr("The contract could not be saved."))
}

/// Steps in order; a later failure is reported without undoing the earlier steps.
async fn execute_onboard(state: &Shared, i: &Value, c: &Ctx) -> TR<(String, Option<String>)> {
    let db = &state.db;
    let name = i["client"]["name"].as_str().unwrap_or("").to_string();
    let currency = match i["client"]["currency"].as_str() { Some(x) => x.to_string(), None => crate::settings_account::company(db).await?.2 };
    let mut body = json!({
        "name": name, "billingContact": i["client"]["billing_contact"].as_str().unwrap_or(""), "billingEmail": i["client"]["billing_email"].as_str().unwrap_or(""),
        "currency": currency, "paymentTermsDays": i["client"]["payment_terms_days"].as_i64().unwrap_or(14), "vatNumber": "", "vatValid": false, "reverseCharge": false, "requiredFields": [],
    });
    if let Some(cc) = i["client"]["country"].as_str() { body["country"] = json!(cc); }
    let r = val(crate::clients::actions::save(State(state.clone()), c.me.clone(), de(body)?).await)?;
    let cid = r["id"].as_str().map(str::to_string).ok_or_else(|| terr("The client could not be created."))?;
    let href = Some(format!("/team/clients?client={cid}"));
    let mut done: Vec<String> = vec!["client".into()];
    let stop = |done: &[String], step: &str, e: ToolErr| (format!("Client {name} created. Done: {}. Not done: {step} ({}).", done.join(", "), e.0), href.clone());
    let people = i["people"].as_array().cloned().unwrap_or_default();
    if !people.is_empty() {
        let list: Vec<Value> = people.iter().map(|p| json!({ "name": p["name"], "email": p["email"], "role": p["role"].as_str().unwrap_or("") })).collect();
        let step = async { val(crate::clients::actions::add_contacts(State(state.clone()), c.me.clone(), Path(cid.clone()), de(json!({ "people": list }))?).await) }.await;
        if let Err(e) = step { return Ok(stop(&done, "people", e)); }
        done.push(format!("{} {}", people.len(), if people.len() == 1 { "person" } else { "people" }));
    }
    if i.get("contract").is_some() {
        let step: TR<()> = async {
            let signers = onboard_signers(i, c);
            let d = contract_draft(state, i["contract"]["template_id"].as_str().unwrap_or(""), i["contract"]["title"].as_str(), &signers, i["contract"].get("variables"), &name).await?;
            let saved = save_contract(state, c, &d, &signers).await?;
            done.push("contract draft".into());
            if send_verdict(i["contract"]["send"] == true, &d) {
                val(crate::contracts::send(State(state.clone()), c.me.clone(), HeaderMap::new(), Path(saved)).await)?;
                if let Some(last) = done.last_mut() { *last = "contract sent".into(); }
            }
            Ok(())
        }.await;
        if let Err(e) = step { return Ok(stop(&done, "contract", e)); }
    }
    if i["invite_to_portal"] == true && !people.is_empty() {
        let emails: Vec<Value> = people.iter().map(|p| p["email"].clone()).collect();
        let step = async { val(crate::clients::actions::invite_people(State(state.clone()), c.me.clone(), Path(cid.clone()), de(json!({ "emails": emails }))?).await) }.await;
        if let Err(e) = step { return Ok(stop(&done, "portal invitations", e)); }
        done.push("portal invitations".into());
    }
    Ok((format!("Client {name} is set up: {}.", done.join(", ")), href))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_like_the_zod_schemas() {
        let ok = parse("create_board_template", &json!({ "name": " Sprint ", "columns": [{ "name": "To do" }, { "name": "Done" }], "extra": 1 })).unwrap();
        assert_eq!(ok, json!({ "name": "Sprint", "columns": [{ "name": "To do" }, { "name": "Done" }] }));
        assert_eq!(parse("create_board_template", &json!({ "name": "x", "columns": [{ "name": "A" }, { "name": "a" }] })).unwrap_err().1, "Column names must be different");
        assert_eq!(parse("create_board_template", &json!({ "name": "x", "columns": [{ "name": "A" }] })).unwrap_err(), ("columns".to_string(), "Too small: expected array to have >=2 items".to_string()));
        let e = parse("onboard_client", &json!({ "client": { "name": "Acme" }, "people": [{ "name": "Ann", "email": "ann@acme.test" }], "contract": { "template_id": "t1", "signer_emails": ["bob@acme.test"] } })).unwrap_err();
        assert_eq!(e, ("contract.signer_emails".to_string(), "bob@acme.test must also be listed in people".to_string()));
        assert_eq!(parse("update_workspace_setting", &json!({ "setting": "company" })).unwrap_err().1, "Change the name or the time zone");
        assert_eq!(parse("update_workspace_setting", &json!({ "setting": "time_rules", "changes": { "nope": true } })).unwrap_err().1, "Unrecognized key: \"nope\"");
        assert!(parse("update_my_notification_settings", &json!({})).is_err());
        let rule = parse("create_automation", &json!({ "board_id": "b1", "rule": { "name": "Done", "trigger": { "type": "TASK_CREATED" }, "conditions": [], "actions": [{ "type": "ADD_LABEL", "label": " new " }] } })).unwrap();
        assert_eq!(rule["rule"]["actions"][0]["label"], "new");
        assert!(parse("create_automation", &json!({ "board_id": "b1", "rule": { "name": "x", "trigger": { "type": "TASK_CREATED" }, "conditions": [], "actions": [] } })).is_err());
        assert_eq!(write_input(("a.b".into(), "m".into())).0, "Invalid input: a.b: m");
        assert!(valid_currency("GBP") && !valid_currency("ABC"));
    }
}
