//! Help & docs (src/app/(app)/help, lib/help-docs.ts, lib/help-docs-list.ts, components/help/HelpBlocks.tsx).
//! The Markdown documents are built into the server (server/help-docs, copied from the Next app's /docs), so only the
//! files listed here can ever be opened: a slug from the URL is looked up in this list, never turned into a path.
//! Owner-only documents (administration and running the server) open for owners (ADMIN) only.
use crate::{auth::Me, ApiError, ApiResult, Shared};
use axum::extract::{Path, State};
use axum::Json;
use serde_json::{json, Value};

pub(crate) struct Doc { pub slug: &'static str, pub file: &'static str, pub title: &'static str, pub group: &'static str, pub owner_only: bool, text: &'static str }

pub(crate) const GROUPS: [&str; 4] = ["Using Omnexiar", "Administering", "AI and integrations", "Running it"];

macro_rules! doc {
    ($slug:literal, $file:literal, $title:literal, $group:literal, $owner:literal) => {
        Doc { slug: $slug, file: $file, title: $title, group: $group, owner_only: $owner, text: include_str!(concat!("../help-docs/", $file)) }
    };
}

pub(crate) const DOCS: [Doc; 24] = [
    doc!("readme", "README.md", "What Omnexiar is", "Using Omnexiar", false),
    doc!("dashboard", "user/dashboard.md", "Overview", "Using Omnexiar", false),
    doc!("boards", "user/boards.md", "Boards and tasks", "Using Omnexiar", false),
    doc!("times", "user/times.md", "Times", "Using Omnexiar", false),
    doc!("chat", "user/chat.md", "Chat", "Using Omnexiar", false),
    doc!("notes", "user/notes.md", "Notes", "Using Omnexiar", false),
    doc!("contracts", "user/contracts.md", "Contracts", "Using Omnexiar", false),
    doc!("clients-and-onboarding", "user/clients-and-onboarding.md", "Clients and onboarding", "Using Omnexiar", false),
    doc!("finance-and-invoicing", "user/finance-and-invoicing.md", "Finance and invoicing", "Using Omnexiar", false),
    doc!("subcontractors", "user/subcontractors.md", "Contractors", "Using Omnexiar", false),
    doc!("expenses", "user/expenses.md", "Expenses and getting paid", "Using Omnexiar", false),
    doc!("client-portal", "user/client-portal.md", "Client portal", "Using Omnexiar", false),
    doc!("settings", "user/settings.md", "Settings", "Using Omnexiar", false),
    doc!("roles-and-permissions", "roles-and-permissions.md", "Roles and permissions", "Using Omnexiar", false),
    doc!("integrations-and-api-keys", "admin/integrations-and-api-keys.md", "Integrations and API keys", "Administering", true),
    doc!("modules", "admin/modules.md", "Modules", "Administering", true),
    doc!("single-sign-on", "admin/single-sign-on.md", "Single sign-on", "Administering", true),
    doc!("email", "admin/email.md", "Email", "Administering", true),
    doc!("wise", "admin/wise.md", "Wise payments", "Administering", true),
    doc!("push-notifications", "admin/push-notifications.md", "Push notifications", "Administering", true),
    doc!("ai-assistant", "ai-assistant.md", "Ask Omnexiar (AI assistant)", "AI and integrations", false),
    doc!("mcp-server", "mcp-server.md", "MCP server", "AI and integrations", false),
    doc!("architecture", "architecture.md", "Architecture", "Running it", true),
    doc!("deployment-and-operations", "deployment-and-operations.md", "Deployment and operations", "Running it", true),
];

pub(crate) fn find(slug: &str) -> Option<&'static Doc> { DOCS.iter().find(|d| d.slug == slug) }
pub(crate) fn can_open(d: &Doc, role: &str) -> bool { !d.owner_only || role == "ADMIN" }

/// posix normalize of dirname(from) + target ("user/boards.md" + "../README.md" → "README.md").
fn join_norm(from: &str, target: &str) -> String {
    let mut parts: Vec<&str> = from.rsplit_once('/').map(|(d, _)| d.split('/').collect()).unwrap_or_default();
    for p in target.split('/') {
        match p { "" | "." => {} ".." => { parts.pop(); } x => parts.push(x) }
    }
    parts.join("/")
}

/// helpHref(): a relative link such as "../user/boards.md#tasks" written in `from` → a Help URL, or None when it is
/// not one of the listed documents.
pub(crate) fn help_href(from: &str, href: &str) -> Option<String> {
    let (path, hash) = match href.find('#') { Some(i) => (&href[..i], &href[i..]), None => (href, "") };
    let path_ok = path.ends_with(".md") && path.len() > 3 && path.chars().all(|c| c.is_ascii_alphanumeric() || "_./-".contains(c));
    let hash_ok = hash.is_empty() || hash[1..].chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if !path_ok || !hash_ok { return None; }
    let target = join_norm(from, path);
    DOCS.iter().find(|d| d.file == target).map(|d| format!("/help/{}{hash}", d.slug))
}

/// GET /api/help — the documents this person may open, by group.
pub async fn list(me: Me) -> ApiResult<Value> {
    let groups: Vec<Value> = GROUPS.iter().filter_map(|g| {
        let rows: Vec<Value> = DOCS.iter().filter(|d| d.group == *g && can_open(d, &me.role)).map(|d| json!({ "slug": d.slug, "title": d.title })).collect();
        (!rows.is_empty()).then(|| json!({ "group": g, "docs": rows }))
    }).collect();
    Ok(Json(json!({ "groups": groups })))
}

/// GET /api/help/{slug} — one document as blocks (the same Markdown reader as Notes import). Relative links to other
/// listed documents come back already turned into Help URLs (`links`), so the page never builds a URL from the text.
pub async fn doc(State(_state): State<Shared>, me: Me, Path(slug): Path<String>) -> ApiResult<Value> {
    let d = find(&slug).filter(|d| can_open(d, &me.role)).ok_or_else(|| ApiError::not_found("Not found"))?;
    let blocks = crate::notes::markdown_to_blocks(d.text);
    let mut links = serde_json::Map::new();
    for b in &blocks {
        let mut texts: Vec<&str> = vec![];
        if let Some(t) = b["text"].as_str() { texts.push(t); }
        if let Some(rows) = b["rows"].as_array() { for r in rows { if let Some(cells) = r.as_array() { texts.extend(cells.iter().filter_map(|c| c.as_str())); } } }
        for t in texts {
            for (_, target) in md_links(t) {
                if let Some(h) = help_href(d.file, &target) { links.insert(target, json!(h)); }
            }
        }
    }
    Ok(Json(json!({ "slug": d.slug, "title": d.title, "file": d.file, "blocks": blocks, "links": links })))
}

/// [label](target) pairs in a line of Markdown.
fn md_links(t: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    let mut rest = t;
    while let Some(i) = rest.find('[') {
        let after = &rest[i + 1..];
        let Some(j) = after.find(']') else { break };
        let label = &after[..j];
        let tail = &after[j + 1..];
        if let Some(inner) = tail.strip_prefix('(') {
            if let Some(k) = inner.find(')') {
                let target = &inner[..k];
                if !label.is_empty() && !label.contains('[') && !target.is_empty() && !target.contains(char::is_whitespace) {
                    out.push((label.to_string(), target.to_string()));
                }
                rest = &inner[k + 1..];
                continue;
            }
        }
        rest = after;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn links_resolve_only_to_listed_docs() {
        assert_eq!(help_href("user/boards.md", "../README.md").as_deref(), Some("/help/readme"));
        assert_eq!(help_href("user/boards.md", "times.md#timer").as_deref(), Some("/help/times#timer"));
        assert_eq!(help_href("README.md", "user/notes.md").as_deref(), Some("/help/notes"));
        assert_eq!(help_href("README.md", "admin/server-hardening.md"), None);
        assert_eq!(help_href("README.md", "https://example.com/x.md"), None);
        assert_eq!(help_href("README.md", "../../etc/passwd.md"), None);
    }
    #[test]
    fn every_doc_is_built_in_and_parses() {
        for d in DOCS.iter() { assert!(!d.text.is_empty(), "{}", d.file); assert!(!crate::notes::markdown_to_blocks(d.text).is_empty()); }
        assert_eq!(md_links("See [Boards](user/boards.md) and [x](https://a.b)."), vec![("Boards".into(), "user/boards.md".into()), ("x".into(), "https://a.b".into())]);
    }
}
