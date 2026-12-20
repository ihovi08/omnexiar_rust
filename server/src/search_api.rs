//! ⌘K search and command palette (src/lib/actions/search.ts globalSearch, and what app/(app)/layout.tsx hands
//! <CommandPalette>). Staff only: client accounts get no palette, and `Me` treats them as signed out.
//!
//! Who sees what (same rules as the current app):
//! - tasks and boards: only boards the person may open (board-access.ts: no members, a member, the creator, or
//!   ADMIN/MANAGER); tasks skip archived ones;
//! - contracts: owners and managers all, everyone else only the ones they made or sign;
//! - people: only owners, managers and Finance (People isn't in anyone else's menu);
//! - channels: public ones and private ones they're in (never direct messages);
//! - notes pages: only with Notes on, and only pages they can read (notes access rules).
use crate::{auth::Me, boards::VISIBLE, settings_account, ApiResult, Shared};
use axum::{
    extract::{Query, State},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Serialize, Debug, PartialEq)]
pub struct Hit {
    pub kind: &'static str,
    pub id: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    pub href: String,
    #[serde(rename = "boardId", skip_serializing_if = "Option::is_none")]
    pub board_id: Option<String>,
}

#[derive(Deserialize)]
pub struct Q {
    #[serde(default)]
    q: String,
}

/// "Project ‣ Board" for a board inside a project (sub-boards.ts boardLabel).
fn board_label(name: &str, parent: Option<&str>) -> String {
    match parent { Some(p) => format!("{p} ‣ {name}"), None => name.to_string() }
}

/// People results open People: only owners, managers and Finance (lib/nav.ts canSeePeople).
pub fn can_see_people(role: &str) -> bool { matches!(role, "ADMIN" | "MANAGER" | "FINANCE") }

/// The search term: trimmed, at most 80 characters; under 2 characters searches nothing.
pub fn term_of(q: &str) -> Option<String> {
    let t: String = q.trim().chars().take(80).collect();
    (t.chars().count() >= 2).then_some(t)
}

fn page_title(icon: &str, title: &str) -> String {
    format!("{} {title}", if icon.starts_with("lucide:") { "📓" } else { icon })
}

/// GET /api/search?q= — globalSearch: tasks, boards, contracts, notes pages, channels, people (in that order).
pub async fn search(State(state): State<Shared>, me: Me, Query(q): Query<Q>) -> ApiResult<Vec<Hit>> {
    let Some(term) = term_of(&q.q) else { return Ok(Json(vec![])) };
    let db = &state.db;
    let privileged = me.privileged();

    let tasks: Vec<(String, String, String, String, Option<String>, String)> = sqlx::query_as(&format!(
        r#"select t.id, t.title, t."boardId", b.name, p.name, c.name from "Task" t
           join "Board" b on b.id = t."boardId" left join "Board" p on p.id = b."parentBoardId" join "Column" c on c.id = t."columnId"
           where strpos(t.title, $3) > 0 and t."archivedAt" is null and {VISIBLE} order by t."updatedAt" desc limit 6"#))
        .bind(&me.id).bind(privileged).bind(&term).fetch_all(db).await?;
    let boards: Vec<(String, String, Option<String>)> = sqlx::query_as(&format!(
        r#"select b.id, b.name, p.name from "Board" b left join "Board" p on p.id = b."parentBoardId"
           where strpos(b.name, $3) > 0 and {VISIBLE} limit 4"#))
        .bind(&me.id).bind(privileged).bind(&term).fetch_all(db).await?;
    let contracts: Vec<(String, String, String)> = sqlx::query_as(
        r#"select c.id, c.title, c.status from "Contract" c where strpos(c.title, $3) > 0
           and ($2 or c."createdById" = $1 or exists (select 1 from "Signer" s where s."contractId" = c.id and s."userId" = $1)) limit 4"#)
        .bind(&me.id).bind(privileged).bind(&term).fetch_all(db).await?;
    let people: Vec<(String, String, Option<String>)> = if can_see_people(&me.role) {
        sqlx::query_as(r#"select id, name, title from "User" where role <> 'CLIENT' and (strpos(name, $1) > 0 or strpos(email, $1) > 0) limit 4"#)
            .bind(&term).fetch_all(db).await?
    } else { vec![] };
    let channels: Vec<(String, String)> = sqlx::query_as(
        r#"select c.id, c.name from "Channel" c where not c."isDirect" and strpos(c.name, $2) > 0
           and (not c."isPrivate" or exists (select 1 from "ChannelMember" m where m."channelId" = c.id and m."userId" = $1)) limit 4"#)
        .bind(&me.id).bind(term.to_lowercase()).fetch_all(db).await?;
    let notes_on = settings_account::modules(db).await?.get("notes").and_then(|v| v.as_bool()).unwrap_or(true);
    let pages = if notes_on { crate::notes::search_visible_pages(db, &me, &term, 5).await? } else { vec![] };

    let mut hits = Vec::new();
    for (id, title, board_id, board, parent, column) in tasks {
        hits.push(Hit { kind: "task", href: format!("/boards/{board_id}?task={id}"), subtitle: Some(format!("{} · {column}", board_label(&board, parent.as_deref()))), board_id: Some(board_id), id, title });
    }
    for (id, name, parent) in boards {
        hits.push(Hit { kind: "board", href: format!("/boards/{id}"), title: board_label(&name, parent.as_deref()), subtitle: Some("Board".into()), board_id: None, id });
    }
    for (id, title, status) in contracts {
        hits.push(Hit { kind: "contract", href: format!("/contracts/{id}"), subtitle: Some(format!("Contract · {}", status.to_lowercase())), board_id: None, id, title });
    }
    for (id, title, icon, private, space) in pages {
        hits.push(Hit { kind: "page", href: format!("/notes/p/{id}"), title: page_title(&icon, &title), subtitle: Some(format!("Notes · {}", if private { "Private".to_string() } else { space })), board_id: None, id });
    }
    for (id, name) in channels {
        hits.push(Hit { kind: "channel", href: format!("/chat/{id}"), title: format!("#{name}"), subtitle: Some("Channel".into()), board_id: None, id });
    }
    for (id, name, title) in people {
        hits.push(Hit { kind: "person", href: format!("/team?u={id}"), title: name, subtitle: Some(title.unwrap_or_else(|| "Teammate".into())), board_id: None, id });
    }
    Ok(Json(hits))
}

/// GET /api/search/palette — what the app layout passes to <CommandPalette>: the module switches as the menu sees
/// them (Contracts only once a contract involves a non-manager; Finance only for pay viewers), whether a timer is
/// running, and the owner / People / subcontractor flags.
pub async fn palette(State(state): State<Shared>, me: Me) -> ApiResult<Value> {
    let db = &state.db;
    let mut modules = settings_account::modules(db).await?;
    let contracts_on = modules.get("contracts").and_then(|v| v.as_bool()) != Some(false);
    let contracts_tab = contracts_on && (me.privileged() || sqlx::query_scalar::<_, bool>(
        r#"select exists(select 1 from "Contract" c where c."createdById" = $1 or exists (select 1 from "Signer" s where s."contractId" = c.id and s."userId" = $1))"#)
        .bind(&me.id).fetch_one(db).await?);
    let see_pay = me.role == "ADMIN" || me.role == "FINANCE";
    let invoicing = modules.get("invoicing").and_then(|v| v.as_bool()).unwrap_or(true) && see_pay;
    modules.insert("contracts".into(), json!(contracts_tab));
    modules.insert("invoicing".into(), json!(invoicing));
    modules.insert("finance".into(), json!(see_pay));
    let running: bool = sqlx::query_scalar(r#"select exists(select 1 from "TimeEntry" where "userId" = $1 and "endedAt" is null)"#)
        .bind(&me.id).fetch_one(db).await?;
    let subcontractor: bool = sqlx::query_scalar(r#"select exists(select 1 from "Subcontractor" where "userId" = $1)"#)
        .bind(&me.id).fetch_one(db).await?;
    Ok(Json(json!({
        "modules": modules,
        "timerRunning": running,
        "owner": me.role == "ADMIN",
        "people": can_see_people(&me.role),
        "subcontractor": subcontractor,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn term_is_trimmed_clipped_and_needs_two_characters() {
        assert_eq!(term_of(" a "), None);
        assert_eq!(term_of("  ab "), Some("ab".into()));
        assert_eq!(term_of(&"x".repeat(100)).map(|t| t.len()), Some(80));
        assert_eq!(term_of("é"), None);
    }

    #[test]
    fn labels_match_the_current_app() {
        assert_eq!(board_label("Design", Some("Website")), "Website ‣ Design");
        assert_eq!(board_label("Design", None), "Design");
        assert_eq!(page_title("lucide:file", "Plan"), "📓 Plan");
        assert_eq!(page_title("🚀", "Launch"), "🚀 Launch");
    }

    #[test]
    fn people_results_only_for_people_roles() {
        assert!(can_see_people("ADMIN") && can_see_people("MANAGER") && can_see_people("FINANCE"));
        assert!(!can_see_people("MEMBER") && !can_see_people("CLIENT"));
    }
}
