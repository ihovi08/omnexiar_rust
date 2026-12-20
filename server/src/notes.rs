//! Notes, part 1: sidebar, Home, spaces, Trash, Updates, Templates, search, and the page and space actions
//! (src/lib/notes/access.ts, queries.ts, blocks.ts, templates.ts and src/lib/actions/notes.ts).
//! Editing a page, comments, sharing and history are in notes_edit.rs (part 2).
//!
//! Who can see what (access.ts): private spaces are their owner's only; owners of the workspace open every other
//! page with full access; a space gives its member row's level, else its general access; a page inherits its
//! parent's level unless the person has their own row on it, and a restricted page lets in only its owner and
//! the people added to it.
use crate::{auth::Me, util, ApiError, ApiResult, Shared};
use axum::{extract::{Path, Query, State}, Json};
use chrono::{Duration, NaiveDateTime};
use rand::Rng;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use crate::notes_inline::{inline_tokens, Tok};

#[path = "notes_edit.rs"]
pub mod edit;

const TRASH_DAYS: i64 = 30;
const NO_PAGE: &str = "You don’t have access to this page";
const NO_SPACE: &str = "You don’t have access to this space";

fn iso(d: NaiveDateTime) -> String { d.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string() }

// ───────────── Levels ─────────────

const NONE: u8 = 0;
const VIEW: u8 = 1;
const COMMENT: u8 = 2;
const EDIT: u8 = 3;
const FULL: u8 = 4;
fn lv(s: &str) -> u8 { match s { "FULL" => FULL, "EDIT" => EDIT, "COMMENT" => COMMENT, "VIEW" => VIEW, _ => NONE } }
fn lv_name(l: u8) -> &'static str { ["NONE", "VIEW", "COMMENT", "EDIT", "FULL"][l.min(4) as usize] }

struct V { id: String, role: String }

#[derive(Clone)]
struct Space {
    id: String, owner_id: String, is_private: bool, access: String, deleted: bool,
    name: String, icon: String, board_id: Option<String>, members: Vec<(String, u8)>,
}
#[derive(Clone)]
struct Page {
    id: String, space_id: String, parent_id: Option<String>, owner_id: String, access: String,
    deleted_at: Option<NaiveDateTime>, title: String, icon: String, updated_at: NaiveDateTime, updated_by: String,
    members: Vec<(String, u8)>, level: u8,
}
impl Page { fn title_or(&self) -> String { if self.title.is_empty() { "Untitled".into() } else { self.title.clone() } } }

fn member(ms: &[(String, u8)], uid: &str) -> Option<u8> { ms.iter().find(|m| m.0 == uid).map(|m| m.1) }

fn space_level(v: &V, s: &Space) -> u8 {
    if s.deleted || v.role == "CLIENT" { return NONE; }
    if s.is_private { return if s.owner_id == v.id { FULL } else { NONE }; }
    if s.owner_id == v.id || v.role == "ADMIN" { return FULL; }
    let general = match s.access.as_str() { "EDIT" => EDIT, "VIEW" => VIEW, _ => NONE };
    member(&s.members, &v.id).unwrap_or(general)
}

/// Level on one page given its ancestors (root first).
fn page_level(v: &V, s: &Space, chain: &[Page]) -> u8 {
    let mut level = space_level(v, s);
    if v.role == "CLIENT" { return NONE; }
    if s.is_private { return level; }
    for p in chain {
        let row = member(&p.members, &v.id);
        if v.role == "ADMIN" { level = FULL; }
        else if p.access == "RESTRICTED" { level = if p.owner_id == v.id { FULL } else { row.unwrap_or(NONE) }; }
        else if let Some(r) = row { level = r; }
        if p.owner_id == v.id { level = FULL; }
    }
    level
}

fn valid_id(id: &str) -> bool { !id.is_empty() && id.len() <= 40 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') }

async fn notes_on(state: &Shared) -> Result<bool, ApiError> {
    let row: Option<(String,)> = sqlx::query_as(r#"select value from "WorkspaceSetting" where key = 'modules'"#).fetch_optional(&state.db).await?;
    Ok(row.and_then(|(v,)| serde_json::from_str::<HashMap<String, Value>>(&v).ok()).and_then(|m| m.get("notes").cloned()).map(|v| v != Value::Bool(false)).unwrap_or(true))
}

async fn guard(state: &Shared, me: &Me) -> Result<V, ApiError> {
    if !notes_on(state).await? { return Err(ApiError::not_found("Notes is switched off for this workspace")); }
    if me.role == "CLIENT" { return Err(ApiError::forbidden(NO_PAGE)); }
    Ok(V { id: me.id.clone(), role: me.role.clone() })
}

// ───────────── Loading ─────────────

type SpaceRowT = (String, String, bool, String, bool, String, String, Option<String>);
const SPACE_COLS: &str = r#"id, "ownerId", "isPrivate", access, "deletedAt" is not null, name, icon, "boardId""#;
fn space_from(r: SpaceRowT, members: Vec<(String, u8)>) -> Space {
    Space { id: r.0, owner_id: r.1, is_private: r.2, access: r.3, deleted: r.4, name: r.5, icon: r.6, board_id: r.7, members }
}
type PageRowT = (String, String, Option<String>, String, String, Option<NaiveDateTime>, String, String, NaiveDateTime, String);
const PAGE_COLS: &str = r#"p.id, p."spaceId", p."parentId", p."ownerId", p.access, p."deletedAt", p.title, p.icon, p."updatedAt", p."updatedById""#;
fn page_from(r: PageRowT, members: Vec<(String, u8)>) -> Page {
    Page { id: r.0, space_id: r.1, parent_id: r.2, owner_id: r.3, access: r.4, deleted_at: r.5, title: r.6, icon: r.7, updated_at: r.8, updated_by: r.9, members, level: NONE }
}

async fn all_space_members(db: &sqlx::PgPool) -> Result<HashMap<String, Vec<(String, u8)>>, ApiError> {
    let rows: Vec<(String, String, String)> = sqlx::query_as(r#"select "spaceId", "userId", level from "NoteSpaceMember" order by "addedAt""#).fetch_all(db).await?;
    let mut m: HashMap<String, Vec<(String, u8)>> = HashMap::new();
    for (s, u, l) in rows { m.entry(s).or_default().push((u, lv(&l))); }
    Ok(m)
}
async fn all_page_members(db: &sqlx::PgPool) -> Result<HashMap<String, Vec<(String, u8)>>, ApiError> {
    let rows: Vec<(String, String, String)> = sqlx::query_as(r#"select "pageId", "userId", level from "NotePageMember" order by "addedAt""#).fetch_all(db).await?;
    let mut m: HashMap<String, Vec<(String, u8)>> = HashMap::new();
    for (p, u, l) in rows { m.entry(p).or_default().push((u, lv(&l))); }
    Ok(m)
}

struct Visible { spaces: Vec<(Space, u8)>, pages: Vec<Page> }

#[allow(clippy::too_many_arguments)]
fn level_of(i: usize, depth: u32, pages: &[Page], by_id: &HashMap<String, usize>, spaces: &HashMap<String, (Space, u8)>, v: &V, memo: &mut HashMap<usize, u8>) -> u8 {
    if let Some(l) = memo.get(&i) { return *l; }
    let p = &pages[i];
    let Some((space, slevel)) = spaces.get(&p.space_id) else { return NONE };
    let inherited = match &p.parent_id {
        Some(pid) => match by_id.get(pid) { Some(&j) if depth < 32 => level_of(j, depth + 1, pages, by_id, spaces, v, memo), _ => NONE },
        None => *slevel,
    };
    let level = if space.is_private { inherited } else {
        let row = member(&p.members, &v.id);
        let mut l = if v.role == "ADMIN" { FULL }
            else if p.access == "RESTRICTED" { if p.owner_id == v.id { FULL } else { row.unwrap_or(NONE) } }
            else { row.unwrap_or(inherited) };
        if p.owner_id == v.id { l = FULL; }
        if let Some(pid) = &p.parent_id { if !by_id.contains_key(pid) { l = NONE; } }
        l
    };
    memo.insert(i, level);
    level
}

/// Everything the caller can see, in one pass (loadVisible): levels are worked out in memory.
async fn load_visible(db: &sqlx::PgPool, v: &V) -> Result<Visible, ApiError> {
    let smem = all_space_members(db).await?;
    let pmem = all_page_members(db).await?;
    let srows: Vec<SpaceRowT> = sqlx::query_as(&format!(r#"select {SPACE_COLS} from "NoteSpace" where "deletedAt" is null order by position, "createdAt""#)).fetch_all(db).await?;
    let spaces: Vec<(Space, u8)> = srows.into_iter().map(|r| {
        let s = space_from(r.clone(), smem.get(&r.0).cloned().unwrap_or_default());
        let l = space_level(v, &s);
        (s, l)
    }).collect();
    let prows: Vec<PageRowT> = sqlx::query_as(&format!(
        r#"select {PAGE_COLS} from "NotePage" p join "NoteSpace" s on s.id = p."spaceId"
           where p."deletedAt" is null and s."deletedAt" is null order by p.position, p."createdAt""#)).fetch_all(db).await?;
    let mut pages: Vec<Page> = prows.into_iter().map(|r| { let m = pmem.get(&r.0).cloned().unwrap_or_default(); page_from(r, m) }).collect();
    let by_id: HashMap<String, usize> = pages.iter().enumerate().map(|(i, p)| (p.id.clone(), i)).collect();
    let smap: HashMap<String, (Space, u8)> = spaces.iter().map(|(s, l)| (s.id.clone(), (s.clone(), *l))).collect();
    let mut memo = HashMap::new();
    let levels: Vec<u8> = (0..pages.len()).map(|i| level_of(i, 0, &pages, &by_id, &smap, v, &mut memo)).collect();
    for (p, l) in pages.iter_mut().zip(levels) { p.level = l; }
    pages.retain(|p| p.level > NONE);
    let spaces = spaces.into_iter().filter(|(s, l)| *l > NONE || pages.iter().any(|p| p.space_id == s.id)).collect();
    Ok(Visible { spaces, pages })
}

async fn page_row(db: &sqlx::PgPool, id: &str) -> Result<Option<Page>, ApiError> {
    let r: Option<PageRowT> = sqlx::query_as(&format!(r#"select {PAGE_COLS} from "NotePage" p where p.id = $1"#)).bind(id).fetch_optional(db).await?;
    let Some(r) = r else { return Ok(None) };
    let ms: Vec<(String, String)> = sqlx::query_as(r#"select "userId", level from "NotePageMember" where "pageId" = $1 order by "addedAt""#).bind(id).fetch_all(db).await?;
    Ok(Some(page_from(r, ms.into_iter().map(|(u, l)| (u, lv(&l))).collect())))
}
async fn space_row(db: &sqlx::PgPool, id: &str) -> Result<Option<Space>, ApiError> {
    let r: Option<SpaceRowT> = sqlx::query_as(&format!(r#"select {SPACE_COLS} from "NoteSpace" where id = $1"#)).bind(id).fetch_optional(db).await?;
    let Some(r) = r else { return Ok(None) };
    let ms: Vec<(String, String)> = sqlx::query_as(r#"select "userId", level from "NoteSpaceMember" where "spaceId" = $1 order by "addedAt""#).bind(id).fetch_all(db).await?;
    Ok(Some(space_from(r, ms.into_iter().map(|(u, l)| (u, lv(&l))).collect())))
}

struct Resolved { page: Page, space: Space, chain: Vec<Page>, level: u8 }
impl Resolved { fn trashed(&self) -> bool { self.chain.iter().any(|p| p.deleted_at.is_some()) } }

/// A page with its ancestor chain and the caller's level. Trashed pages resolve too (for restore).
async fn resolve_page(db: &sqlx::PgPool, v: &V, id: &str) -> Result<Option<Resolved>, ApiError> {
    if !valid_id(id) { return Ok(None); }
    let Some(page) = page_row(db, id).await? else { return Ok(None) };
    let Some(space) = space_row(db, &page.space_id).await? else { return Ok(None) };
    let mut chain = vec![page.clone()];
    let mut parent = page.parent_id.clone();
    let mut guard = 0;
    while let Some(pid) = parent {
        if guard >= 32 { break; }
        guard += 1;
        let Some(p) = page_row(db, &pid).await? else { break };
        parent = p.parent_id.clone();
        chain.insert(0, p);
    }
    let level = page_level(v, &space, &chain);
    Ok(Some(Resolved { page, space, chain, level }))
}

async fn require_page(db: &sqlx::PgPool, v: &V, id: &str, need: u8, allow_trashed: bool) -> Result<Resolved, ApiError> {
    let r = resolve_page(db, v, id).await?;
    let Some(r) = r.filter(|r| r.level >= need && r.level > NONE) else { return Err(ApiError::forbidden(NO_PAGE)) };
    if !allow_trashed && r.trashed() { return Err(ApiError::forbidden("This page is in Trash")); }
    Ok(r)
}

async fn require_space(db: &sqlx::PgPool, v: &V, id: &str, need: u8) -> Result<(Space, u8), ApiError> {
    if !valid_id(id) { return Err(ApiError::forbidden(NO_SPACE)); }
    let Some(s) = space_row(db, id).await? else { return Err(ApiError::forbidden(NO_SPACE)) };
    let l = space_level(v, &s);
    if l == NONE || l < need { return Err(ApiError::forbidden(NO_SPACE)); }
    Ok((s, l))
}

// === api ===
/// requireSpaceLevel(user, spaceId, "EDIT") for the assistant's note tool: the space's name when `me` may add pages.
pub(crate) async fn editable_space_name(state: &Shared, me: &Me, id: &str) -> Result<String, ApiError> {
    let v = guard(state, me).await?;
    Ok(require_space(&state.db, &v, id, EDIT).await?.0.name)
}

fn tree(pages: &[&Page], parent: Option<&str>) -> Vec<Value> {
    pages.iter().filter(|p| p.parent_id.as_deref() == parent)
        .map(|p| json!({ "id": p.id, "title": p.title_or(), "icon": p.icon, "children": tree(pages, Some(&p.id)) })).collect()
}

fn path_of(p: &Page, spaces: &[(Space, u8)], by_id: &HashMap<&str, &Page>) -> String {
    let s = spaces.iter().find(|(s, _)| s.id == p.space_id);
    let mut parts = vec![match s { Some((s, _)) if s.is_private => "Private".to_string(), Some((s, _)) => s.name.clone(), None => String::new() }];
    let mut trail = vec![];
    let mut cur = p.parent_id.as_deref().and_then(|id| by_id.get(id));
    let mut i = 0;
    while let Some(c) = cur {
        if i >= 8 { break; }
        i += 1;
        trail.insert(0, c.title_or());
        cur = c.parent_id.as_deref().and_then(|id| by_id.get(id));
    }
    parts.extend(trail);
    parts.join(" / ")
}

async fn updates_since(db: &sqlx::PgPool, uid: &str) -> Result<NaiveDateTime, ApiError> {
    let r: Option<(NaiveDateTime,)> = sqlx::query_as(r#"select "updatesSeenAt" from "NoteUserState" where "userId" = $1"#).bind(uid).fetch_optional(db).await?;
    Ok(r.map(|x| x.0).unwrap_or_else(|| util::now() - Duration::days(7)))
}

async fn boards_list(db: &sqlx::PgPool) -> Result<Vec<Value>, ApiError> {
    let rows: Vec<(String, String)> = sqlx::query_as(r#"select id, name from "Board" where "archivedAt" is null order by name"#).fetch_all(db).await?;
    Ok(rows.into_iter().map(|(id, name)| json!({ "id": id, "name": name })).collect())
}

// ───────────── Blocks (blocks.ts) ─────────────

const BLOCK_TYPES: [&str; 16] = ["p", "h1", "h2", "h3", "bullet", "numbered", "todo", "quote", "callout", "code", "table", "toggle", "divider", "task", "contract", "timesheet"];
const MAX_BLOCKS: usize = 1500;
const MAX_TEXT: usize = 8000;

pub(crate) fn new_block_id() -> String {
    const A: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut r = rand::thread_rng();
    (0..12).map(|_| A[r.gen_range(0..36)] as char).collect()
}

/// The stored blocks, or none when the JSON doesn't match the block model (parseBlocks).
pub(crate) fn parse_blocks(content: &str) -> Vec<Value> {
    let Ok(Value::Array(list)) = serde_json::from_str::<Value>(content) else { return vec![] };
    if list.len() > MAX_BLOCKS { return vec![]; }
    let ok = list.iter().all(|b| {
        let id_ok = b["id"].as_str().is_some_and(|id| (4..=40).contains(&id.len()) && valid_id(id));
        let t_ok = b["type"].as_str().is_some_and(|t| BLOCK_TYPES.contains(&t));
        let text_ok = ["text", "body"].iter().all(|k| b[k].is_null() || b[k].as_str().is_some_and(|s| s.chars().count() <= MAX_TEXT));
        id_ok && t_ok && text_ok
    });
    if ok { list } else { vec![] }
}

pub(crate) fn inline_plain(text: &str) -> String {
    inline_tokens(text).into_iter().map(|t| match t {
        Tok::Text(s) | Tok::Mention(s) | Tok::Bold(s) | Tok::Strike(s) | Tok::Code(s) | Tok::Italic(s) => s,
        Tok::Task(s, _) | Tok::Link(s, _) => s,
    }).collect()
}

pub(crate) fn blocks_to_plain(blocks: &[Value]) -> String {
    let mut out: Vec<String> = vec![];
    for b in blocks {
        if let Some(t) = b["text"].as_str().filter(|t| !t.is_empty()) { out.push(inline_plain(t)); }
        if let Some(t) = b["body"].as_str().filter(|t| !t.is_empty()) { out.push(inline_plain(t)); }
        if let Some(rows) = b["rows"].as_array() {
            out.push(rows.iter().map(|r| r.as_array().map(|c| c.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(" ")).unwrap_or_default()).collect::<Vec<_>>().join(" "));
        }
    }
    out.join("\n").chars().take(50_000).collect()
}

fn clip(s: &str, n: usize) -> String { s.chars().take(n).collect() }

/// Markdown import (markdownToBlocks).
pub(crate) fn markdown_to_blocks(md: &str) -> Vec<Value> {
    let text = md.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out: Vec<Value> = vec![];
    let mut para: Vec<String> = vec![];
    fn flush(para: &mut Vec<String>, out: &mut Vec<Value>) {
        if !para.is_empty() { out.push(json!({ "id": new_block_id(), "type": "p", "text": clip(&para.join(" "), MAX_TEXT) })); para.clear(); }
    }
    let is_sep = |c: &str| {
        let t = c.strip_prefix(':').unwrap_or(c);
        let t = t.strip_suffix(':').unwrap_or(t);
        t.len() >= 2 && t.chars().all(|x| x == '-')
    };
    let mut i = 0;
    while i < lines.len() && out.len() < MAX_BLOCKS {
        let t = lines[i].trim_end().trim();
        if let Some(rest) = t.strip_prefix("```") {
            flush(&mut para, &mut out);
            let lang = clip(rest.trim(), 24);
            let mut code = vec![];
            i += 1;
            while i < lines.len() && !lines[i].trim().starts_with("```") { code.push(lines[i]); i += 1; }
            out.push(json!({ "id": new_block_id(), "type": "code", "lang": if lang.is_empty() { "Plain text".to_string() } else { lang }, "text": clip(&code.join("\n"), MAX_TEXT) }));
            i += 1;
            continue;
        }
        if t.is_empty() { flush(&mut para, &mut out); i += 1; continue; }
        if t.starts_with('|') {
            flush(&mut para, &mut out);
            let mut rows: Vec<Vec<String>> = vec![];
            while i < lines.len() && lines[i].trim().starts_with('|') {
                let l = lines[i].trim();
                let l = l.strip_prefix('|').unwrap_or(l);
                let l = l.strip_suffix('|').unwrap_or(l);
                let cells: Vec<String> = l.split('|').map(|x| clip(x.trim(), 500)).collect();
                i += 1;
                if cells.iter().all(|x| is_sep(x)) { continue; }
                rows.push(cells.into_iter().take(12).collect());
            }
            if !rows.is_empty() { rows.truncate(60); out.push(json!({ "id": new_block_id(), "type": "table", "rows": rows })); }
            continue;
        }
        let hashes = t.chars().take_while(|&x| x == '#').count();
        if (1..=3).contains(&hashes) && t[hashes..].starts_with(|x: char| x.is_whitespace()) {
            flush(&mut para, &mut out);
            out.push(json!({ "id": new_block_id(), "type": (["h1", "h2", "h3"][hashes - 1]), "text": clip(t[hashes..].trim_start(), MAX_TEXT) }));
            i += 1; continue;
        }
        let list_rest = |t: &str, marks: &[char]| -> Option<String> {
            let mut ch = t.chars();
            let m = ch.next()?;
            if !marks.contains(&m) { return None; }
            let rest = ch.as_str();
            if !rest.starts_with(|x: char| x.is_whitespace()) { return None; }
            Some(rest.trim_start().to_string())
        };
        if let Some(rest) = list_rest(t, &['-', '*']) {
            let b = rest.as_bytes();
            if b.len() >= 3 && b[0] == b'[' && b[2] == b']' && matches!(b[1], b' ' | b'x' | b'X') && (b.len() == 3 || (b[3] as char).is_whitespace()) {
                flush(&mut para, &mut out);
                out.push(json!({ "id": new_block_id(), "type": "todo", "checked": b[1] != b' ', "text": rest[3..].trim_start() }));
                i += 1; continue;
            }
        }
        if let Some(rest) = list_rest(t, &['-', '*', '+']) {
            flush(&mut para, &mut out);
            out.push(json!({ "id": new_block_id(), "type": "bullet", "text": rest }));
            i += 1; continue;
        }
        let digits = t.chars().take_while(|x| x.is_ascii_digit()).count();
        if digits > 0 {
            let after = &t[digits..];
            if (after.starts_with('.') || after.starts_with(')')) && after[1..].starts_with(|x: char| x.is_whitespace()) {
                flush(&mut para, &mut out);
                out.push(json!({ "id": new_block_id(), "type": "numbered", "text": after[1..].trim_start() }));
                i += 1; continue;
            }
        }
        if let Some(rest) = t.strip_prefix('>') {
            flush(&mut para, &mut out);
            out.push(json!({ "id": new_block_id(), "type": "quote", "text": rest.strip_prefix(' ').unwrap_or(rest) }));
            i += 1; continue;
        }
        if t.len() >= 3 && (t.chars().all(|x| x == '-') || t.chars().all(|x| x == '*') || t.chars().all(|x| x == '_')) {
            flush(&mut para, &mut out);
            out.push(json!({ "id": new_block_id(), "type": "divider" }));
            i += 1; continue;
        }
        para.push(t.to_string());
        i += 1;
    }
    flush(&mut para, &mut out);
    out
}

// ───────────── Templates (templates.ts) ─────────────

struct Template { key: &'static str, icon: &'static str, name: &'static str, desc: &'static str, title: &'static str }
const TEMPLATES: [Template; 6] = [
    Template { key: "spec", icon: "🧩", name: "Software spec", desc: "Goals, scope, API, rollout", title: "Untitled spec" },
    Template { key: "runbook", icon: "🛠", name: "Runbook", desc: "Alerts, steps, rollback", title: "Untitled runbook" },
    Template { key: "adr", icon: "🧭", name: "Decision record (ADR)", desc: "Context, decision, consequences", title: "ADR: " },
    Template { key: "api", icon: "🔌", name: "API reference", desc: "Endpoints, auth, errors", title: "API reference" },
    Template { key: "meeting", icon: "🗓", name: "Meeting notes", desc: "Agenda, notes, action items → tasks", title: "Meeting notes" },
    Template { key: "release", icon: "📣", name: "Release notes", desc: "What’s new, fixes, breaking changes", title: "Release notes" },
];

fn bl(t: &str, text: &str) -> Value { json!({ "id": new_block_id(), "type": t, "text": text }) }
fn blx(t: &str, text: &str, extra: Value) -> Value {
    let mut b = bl(t, text);
    if let (Some(o), Value::Object(e)) = (b.as_object_mut(), extra) { o.extend(e); }
    b
}
fn todo(text: &str) -> Value { blx("todo", text, json!({ "checked": false })) }
fn table(rows: Value) -> Value { json!({ "id": new_block_id(), "type": "table", "text": "", "rows": rows }) }

fn template_blocks(key: &str) -> Vec<Value> {
    match key {
        "spec" => vec![
            bl("h2", "Overview"), bl("p", "What are we building, and for whom? One paragraph."),
            blx("callout", "Link the board for this work in Project above, so tasks and notes stay together.", json!({ "emoji": "💡" })),
            bl("h2", "Goals"), bl("bullet", "Goal 1"), bl("bullet", "Goal 2"),
            bl("h2", "Non-goals"), bl("bullet", "Out of scope for this release"),
            bl("h2", "API"), blx("code", "{\n  \"endpoint\": \"/v1/…\"\n}", json!({ "lang": "JSON" })),
            bl("h2", "Rollout"), todo("Feature flag on staging"), todo("Load test"), todo("Enable for 10% of traffic"),
            bl("h2", "Open questions"), blx("toggle", "Question", json!({ "body": "Answer once decided." })),
        ],
        "runbook" => vec![
            blx("callout", "Use this page during an incident. Keep steps short and copy-pasteable.", json!({ "emoji": "🚨" })),
            bl("h2", "Alerts"), table(json!([["Alert", "Threshold", "Owner"], ["", "", ""]])),
            bl("h2", "Steps"), bl("numbered", "Confirm the alert is real (dashboards, logs)."), bl("numbered", "Post in #engineering that you are on it."), bl("numbered", "Mitigate: scale up, fail over or roll back."),
            bl("h2", "Rollback"), blx("code", "# commands to roll back", json!({ "lang": "Shell" })),
            bl("h2", "After the incident"), todo("Write the incident summary"), todo("Create follow-up tasks on the board"),
        ],
        "adr" => vec![
            bl("h2", "Context"), bl("p", "What is the issue that motivates this decision?"),
            bl("h2", "Decision"), bl("p", "What are we doing?"),
            bl("h2", "Options considered"), table(json!([["Option", "Pros", "Cons"], ["", "", ""], ["", "", ""]])),
            bl("h2", "Consequences"), bl("bullet", "What becomes easier"), bl("bullet", "What becomes harder"),
        ],
        "api" => vec![
            bl("h2", "Authentication"), bl("p", "Send a bearer token in the Authorization header."),
            bl("h2", "Endpoints"), table(json!([["Method", "Path", "Description"], ["GET", "/v1/…", ""], ["POST", "/v1/…", ""]])),
            bl("h3", "Example request"), blx("code", "curl -H \"Authorization: Bearer $TOKEN\" https://api.example.com/v1/…", json!({ "lang": "Shell" })),
            bl("h2", "Errors"), table(json!([["Code", "Meaning"], ["400", "Invalid request"], ["401", "Missing or invalid token"], ["429", "Too many requests"]])),
        ],
        "meeting" => vec![
            bl("h2", "Agenda"), bl("numbered", ""),
            bl("h2", "Notes"), bl("bullet", ""),
            bl("h2", "Action items"), todo(""),
            blx("callout", "Type / then “Task from a board” to link an action item to a real task.", json!({ "emoji": "✅" })),
        ],
        "release" => vec![
            bl("h2", "What’s new"), bl("bullet", ""),
            bl("h2", "Fixes"), bl("bullet", ""),
            bl("h2", "Breaking changes"), blx("callout", "List anything clients must change before upgrading.", json!({ "emoji": "⚠️" })),
        ],
        _ => vec![],
    }
}

fn templates_json() -> Vec<Value> {
    TEMPLATES.iter().map(|t| {
        let outline: Vec<String> = template_blocks(t.key).iter().filter(|b| b["type"] == "h2").map(|b| b["text"].as_str().unwrap_or_default().to_string()).collect();
        json!({ "key": t.key, "icon": t.icon, "name": t.name, "desc": t.desc, "outline": outline })
    }).collect()
}

// ───────────── Sidebar ─────────────

pub async fn sidebar(State(state): State<Shared>, me: Me) -> ApiResult<Value> {
    let v = guard(&state, &me).await?;
    let db = &state.db;
    let vis = load_visible(db, &v).await?;
    let visible: HashMap<&str, &Page> = vis.pages.iter().map(|p| (p.id.as_str(), p)).collect();
    let favs: Vec<(String, NaiveDateTime)> = sqlx::query_as(r#"select "pageId", "createdAt" from "NoteFavorite" where "userId" = $1 order by "createdAt""#).bind(&v.id).fetch_all(db).await?;
    let sfavs: Vec<(String, NaiveDateTime)> = sqlx::query_as(r#"select "spaceId", "createdAt" from "NoteSpaceFavorite" where "userId" = $1 order by "createdAt""#).bind(&v.id).fetch_all(db).await?;
    let board_ids: Vec<String> = vis.spaces.iter().filter_map(|(s, _)| s.board_id.clone()).collect();
    let clients: Vec<(String, Option<String>)> = sqlx::query_as(r#"select id, client from "Board" where id = any($1)"#).bind(&board_ids).fetch_all(db).await?;
    let since = updates_since(db, &v.id).await?;
    let ids: Vec<String> = vis.pages.iter().map(|p| p.id.clone()).collect();
    let updates = count_updates(db, &v.id, &ids, since).await?;

    let mut favorites: Vec<(NaiveDateTime, Value)> = vec![];
    for (pid, at) in favs {
        if let Some(p) = visible.get(pid.as_str()) { favorites.push((at, json!({ "href": format!("/notes/p/{}", p.id), "title": p.title_or(), "icon": p.icon }))); }
    }
    for (sid, at) in sfavs {
        if let Some((s, _)) = vis.spaces.iter().find(|(s, _)| s.id == sid && !s.is_private) { favorites.push((at, json!({ "href": format!("/notes/s/{}", s.id), "title": s.name, "icon": s.icon }))); }
    }
    favorites.sort_by_key(|f| f.0);
    let spaces: Vec<Value> = vis.spaces.iter().filter(|(s, _)| !s.is_private).map(|(s, l)| {
        let pages: Vec<&Page> = vis.pages.iter().filter(|p| p.space_id == s.id).collect();
        let label = s.board_id.as_ref().and_then(|b| clients.iter().find(|c| &c.0 == b)).and_then(|c| c.1.clone());
        json!({ "id": s.id, "name": s.name, "icon": s.icon, "level": lv_name(*l), "label": label, "pages": tree(&pages, None) })
    }).collect();
    let private_ids: HashSet<&str> = vis.spaces.iter().filter(|(s, _)| s.is_private).map(|(s, _)| s.id.as_str()).collect();
    let private: Vec<&Page> = vis.pages.iter().filter(|p| private_ids.contains(p.space_id.as_str())).collect();
    let private_space = vis.spaces.iter().find(|(s, _)| s.is_private && s.owner_id == v.id).map(|(s, _)| s.id.clone());
    Ok(Json(json!({
        "favorites": favorites.into_iter().map(|f| f.1).collect::<Vec<_>>(),
        "spaces": spaces, "privateSpaceId": private_space, "private": tree(&private, None), "updates": updates,
        "boards": boards_list(db).await?, "meId": v.id,
    })))
}

async fn count_updates(db: &sqlx::PgPool, uid: &str, ids: &[String], since: NaiveDateTime) -> Result<i64, ApiError> {
    if ids.is_empty() { return Ok(0); }
    let (a,): (i64,) = sqlx::query_as(r#"select count(*) from "NotePageVersion" where "pageId" = any($1) and "editedById" <> $2 and "createdAt" > $3"#).bind(ids).bind(uid).bind(since).fetch_one(db).await?;
    let (b,): (i64,) = sqlx::query_as(r#"select count(*) from "NoteComment" where "pageId" = any($1) and "authorId" <> $2 and "createdAt" > $3"#).bind(ids).bind(uid).bind(since).fetch_one(db).await?;
    Ok(a + b)
}

// ───────────── Home ─────────────

fn editable_spaces(vis: &Visible, v: &V) -> Vec<Value> {
    let mut out: Vec<Value> = vis.spaces.iter().filter(|(s, l)| *l >= EDIT && (!s.is_private || s.owner_id == v.id))
        .map(|(s, _)| json!({ "id": s.id, "name": if s.is_private { "Private (only you)".to_string() } else { s.name.clone() }, "icon": s.icon })).collect();
    if !vis.spaces.iter().any(|(s, _)| s.is_private && s.owner_id == v.id) { out.insert(0, json!({ "id": "", "name": "Private (only you)", "icon": "🔒" })); }
    out
}

pub async fn home(State(state): State<Shared>, me: Me) -> ApiResult<Value> {
    let v = guard(&state, &me).await?;
    let db = &state.db;
    let vis = load_visible(db, &v).await?;
    let ids: Vec<String> = vis.pages.iter().map(|p| p.id.clone()).collect();
    let by_id: HashMap<&str, &Page> = vis.pages.iter().map(|p| (p.id.as_str(), p)).collect();
    let visits: Vec<(String,)> = sqlx::query_as(r#"select "pageId" from "NoteVisit" where "userId" = $1 and "pageId" = any($2) order by "visitedAt" desc limit 4"#).bind(&v.id).bind(&ids).fetch_all(db).await?;
    let users: Vec<(String, String)> = sqlx::query_as(r#"select id, name from "User" where role <> 'CLIENT'"#).fetch_all(db).await?;
    let name_of: HashMap<&str, &str> = users.iter().map(|u| (u.0.as_str(), u.1.as_str())).collect();
    let board_ids: Vec<String> = vis.spaces.iter().filter_map(|(s, _)| s.board_id.clone()).collect();
    let clients: Vec<(String, Option<String>)> = sqlx::query_as(r#"select id, client from "Board" where id = any($1)"#).bind(&board_ids).fetch_all(db).await?;
    let editors: Vec<(String, String)> = sqlx::query_as(r#"select "pageId", "editedById" from "NotePageVersion" where "pageId" = any($1) order by "createdAt" desc limit 400"#).bind(&ids).fetch_all(db).await?;
    let person = |id: &str| name_of.get(id).map(|n| json!({ "id": id, "name": n }));

    let recent: Vec<Value> = visits.iter().filter_map(|(pid,)| by_id.get(pid.as_str())).map(|p| {
        let mut eds: Vec<&str> = vec![];
        for (pg, e) in &editors { if pg == &p.id && !eds.contains(&e.as_str()) { eds.push(e); } }
        eds.truncate(2);
        if eds.is_empty() { eds.push(&p.updated_by); }
        json!({
            "id": p.id, "title": p.title_or(), "icon": p.icon, "path": path_of(p, &vis.spaces, &by_id),
            "people": eds.iter().filter_map(|id| person(id)).collect::<Vec<_>>(),
            "byId": p.updated_by, "byName": name_of.get(p.updated_by.as_str()).copied().unwrap_or("Someone"), "at": iso(p.updated_at),
        })
    }).collect();
    let spaces: Vec<Value> = vis.spaces.iter().filter(|(s, _)| !s.is_private).map(|(s, _)| {
        let count = vis.pages.iter().filter(|p| p.space_id == s.id).count();
        let client = s.board_id.as_ref().and_then(|b| clients.iter().find(|c| &c.0 == b)).and_then(|c| c.1.clone());
        let editors_n = s.members.iter().filter(|m| m.1 >= EDIT).count();
        let n = s.members.len();
        let access = match s.access.as_str() {
            "RESTRICTED" => format!("Restricted · {n} {}", if n == 1 { "person" } else { "people" }),
            "VIEW" => format!("Everyone can view · editors: {editors_n}"),
            _ => match client { Some(c) => format!("{c} team can edit"), None => "Everyone can edit".into() },
        };
        let shown: Vec<&str> = if n > 0 { s.members.iter().map(|m| m.0.as_str()).collect() } else { vec![s.owner_id.as_str()] };
        json!({
            "id": s.id, "name": s.name, "icon": s.icon,
            "meta": format!("{count} {} · {}", if count == 1 { "page" } else { "pages" }, if s.board_id.is_some() { "linked to board" } else { "company-wide" }),
            "people": shown.iter().take(3).filter_map(|id| person(id)).collect::<Vec<_>>(), "access": access,
        })
    }).collect();
    Ok(Json(json!({
        "recent": recent, "spaces": spaces, "hasPages": !vis.pages.is_empty(), "editableSpaces": editable_spaces(&vis, &v),
        "templates": templates_json(), "meId": v.id,
    })))
}

// ───────────── Page (read-only for now) ─────────────

pub async fn page(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let v = guard(&state, &me).await?;
    let db = &state.db;
    let Some(r) = resolve_page(db, &v, &id).await?.filter(|r| r.level > NONE) else { return Err(ApiError::forbidden(NO_PAGE)) };
    if r.trashed() { return Ok(Json(json!({ "trashed": true, "id": r.page.id, "title": r.page.title_or() }))); }
    type Full = (String, Option<String>, i32, Option<String>, Option<String>, Option<String>, bool);
    let (content, cover, version, status, tags, board_id, client_shared): Full = sqlx::query_as(
        r#"select content, cover, version, status, tags, "boardId", "clientShared" from "NotePage" where id = $1"#).bind(&r.page.id).fetch_one(db).await?;
    let blocks = parse_blocks(&content);
    sqlx::query(r#"insert into "NoteVisit" ("userId", "pageId", "visitedAt") values ($1, $2, $3)
                   on conflict ("userId", "pageId") do update set "visitedAt" = excluded."visitedAt""#)
        .bind(&v.id).bind(&r.page.id).bind(util::now()).execute(db).await?;

    let refs = |t: &str| -> Vec<String> {
        let mut out: Vec<String> = vec![];
        for b in &blocks { if b["type"] == t { if let Some(x) = b["ref"].as_str() { if !out.iter().any(|o| o == x) { out.push(x.into()); } } } }
        out
    };
    let embeds = load_embeds(db, &v, &refs("task"), &refs("contract"), &refs("timesheet")).await?;

    let board: Option<(String, String)> = match &board_id { Some(b) => sqlx::query_as(r#"select id, name from "Board" where id = $1"#).bind(b).fetch_optional(db).await?, None => None };
    let names: Vec<(String, String)> = sqlx::query_as(r#"select id, name from "User" where id = any($1)"#).bind(vec![r.page.owner_id.clone(), r.page.updated_by.clone()]).fetch_all(db).await?;
    let name = |id: &str| names.iter().find(|n| n.0 == id).map(|n| n.1.clone());
    let linked: Vec<(String, String, String)> = sqlx::query_as(
        r#"select t.id, t.title, t."boardId" from "NotePageTask" x join "Task" t on t.id = x."taskId" where x."pageId" = $1"#).bind(&r.page.id).fetch_all(db).await?;
    let (versions,): (i64,) = sqlx::query_as(r#"select count(*) from "NotePageVersion" where "pageId" = $1"#).bind(&r.page.id).fetch_one(db).await?;
    let favorite: Option<(String,)> = sqlx::query_as(r#"select "pageId" from "NoteFavorite" where "userId" = $1 and "pageId" = $2"#).bind(&v.id).bind(&r.page.id).fetch_optional(db).await?;
    let (comments,): (i64,) = sqlx::query_as(r#"select count(*) from "NoteComment" where "pageId" = $1"#).bind(&r.page.id).fetch_one(db).await?;

    // Everyone (active) and their level on the page: "6 can edit".
    let users: Vec<(String, String)> = sqlx::query_as(r#"select id, role from "User" where active and role <> 'CLIENT'"#).fetch_all(db).await?;
    let levels: Vec<u8> = users.into_iter().map(|(id, role)| page_level(&V { id, role }, &r.space, &r.chain)).filter(|l| *l > NONE).collect();
    let can_edit = levels.iter().filter(|l| **l >= EDIT).count();
    let shared = if client_shared { "shared with client" } else { "not shared with client" };
    let badge = if r.space.is_private { "Private · only you".to_string() }
        else if r.page.access == "RESTRICTED" { format!("Restricted · {} {} · {shared}", levels.len(), if levels.len() == 1 { "person" } else { "people" }) }
        else { format!("{} space · {can_edit} can edit · {shared}", r.space.name) };

    let space_client: Option<(Option<String>,)> = match &r.space.board_id { Some(b) => sqlx::query_as(r#"select client from "Board" where id = $1"#).bind(b).fetch_optional(db).await?, None => None };
    let page_client: Option<(Option<String>,)> = match &board_id { Some(b) => sqlx::query_as(r#"select client from "Board" where id = $1"#).bind(b).fetch_optional(db).await?, None => None };
    let client = space_client.and_then(|c| c.0).or(page_client.and_then(|c| c.0));
    let share = edit::share_info(db, &v, &r, client_shared, client).await?;
    let threads = edit::threads(db, &r.page.id).await?;

    let mut crumbs = vec![if r.space.is_private { json!({ "label": "🔒 Private", "href": "/notes" }) } else { json!({ "label": format!("{} {}", r.space.icon, r.space.name), "href": format!("/notes/s/{}", r.space.id) }) }];
    for a in &r.chain[..r.chain.len() - 1] { crumbs.push(json!({ "label": a.title_or(), "href": format!("/notes/p/{}", a.id) })); }

    Ok(Json(json!({
        "trashed": false, "id": r.page.id, "title": r.page.title, "icon": r.page.icon, "cover": cover, "blocks": blocks, "version": version,
        "status": status, "tags": tags.map(|t| t.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect::<Vec<_>>()).unwrap_or_default(),
        "board": board.map(|b| json!({ "id": b.0, "name": b.1 })),
        "owner": name(&r.page.owner_id).map(|n| json!({ "id": r.page.owner_id, "name": n })),
        "lastEdit": { "name": name(&r.page.updated_by).unwrap_or_else(|| "Someone".into()), "at": iso(r.page.updated_at) },
        "linkedTasks": linked.into_iter().map(|(id, title, b)| json!({ "id": id, "title": title, "href": format!("/boards/{b}?task={id}") })).collect::<Vec<_>>(),
        "versions": versions, "comments": comments, "favorite": favorite.is_some(), "level": lv_name(r.level), "embeds": embeds,
        "crumbs": crumbs, "badge": badge, "spaceId": r.space.id, "isPrivate": r.space.is_private, "share": share, "threads": threads,
    })))
}

/// Live data for the Omnexiar blocks (loadEmbeds): task card, contract status, hours on a board in the last 14 days.
async fn load_embeds(db: &sqlx::PgPool, v: &V, tasks: &[String], contracts: &[String], boards: &[String]) -> Result<Value, ApiError> {
    let now = util::now();
    let secs = |d: i32, s: NaiveDateTime, e: Option<NaiveDateTime>| -> i64 { if e.is_some() { d as i64 } else { (now - s).num_seconds().max(0) } };
    let mut t_out = serde_json::Map::new();
    if !tasks.is_empty() {
        let rows: Vec<(String, String, String, String, Option<String>)> = sqlx::query_as(
            r#"select t.id, t.title, t."boardId", c.name, u.name from "Task" t join "Column" c on c.id = t."columnId" left join "User" u on u.id = t."assigneeId" where t.id = any($1)"#)
            .bind(tasks).fetch_all(db).await?;
        let te: Vec<(String, i32, NaiveDateTime, Option<NaiveDateTime>)> = sqlx::query_as(r#"select "taskId", "durationSec", "startedAt", "endedAt" from "TimeEntry" where "taskId" = any($1)"#).bind(tasks).fetch_all(db).await?;
        for (id, title, board, status, assignee) in rows {
            let mine: Vec<_> = te.iter().filter(|e| e.0 == id).collect();
            t_out.insert(id.clone(), json!({
                "title": title, "href": format!("/boards/{board}?task={id}"), "status": status, "assignee": assignee,
                "loggedSec": mine.iter().map(|e| secs(e.1, e.2, e.3)).sum::<i64>(), "running": mine.iter().any(|e| e.3.is_none()),
            }));
        }
    }
    let mut c_out = serde_json::Map::new();
    if !contracts.is_empty() {
        let rows: Vec<(String, String, String, i64, i64)> = sqlx::query_as(
            r#"select c.id, c.title, c.status,
                      (select count(*) from "Signer" s where s."contractId" = c.id and s.status = 'SIGNED'),
                      (select count(*) from "Signer" s where s."contractId" = c.id)
               from "Contract" c where c.id = any($1)
                 and ($2 or c."createdById" = $3 or exists (select 1 from "Signer" s where s."contractId" = c.id and s."userId" = $3))"#)
            .bind(contracts).bind(v.role == "ADMIN" || v.role == "MANAGER").bind(&v.id).fetch_all(db).await?;
        for (id, title, status, signed, signers) in rows {
            c_out.insert(id.clone(), json!({ "title": title, "href": format!("/contracts/{id}"), "status": status, "signed": signed, "signers": signers }));
        }
    }
    let mut b_out = serde_json::Map::new();
    if !boards.is_empty() {
        let rows: Vec<(String, String, Option<String>)> = sqlx::query_as(r#"select id, name, client from "Board" where id = any($1)"#).bind(boards).fetch_all(db).await?;
        let te: Vec<(String, i32, NaiveDateTime, Option<NaiveDateTime>, String)> = sqlx::query_as(
            r#"select t."boardId", e."durationSec", e."startedAt", e."endedAt", e."userId" from "TimeEntry" e join "Task" t on t.id = e."taskId"
               where t."boardId" = any($1) and e."startedAt" >= $2"#).bind(boards).bind(now - Duration::days(14)).fetch_all(db).await?;
        for (id, name, client) in rows {
            let mine: Vec<_> = te.iter().filter(|e| e.0 == id).collect();
            let people: HashSet<&str> = mine.iter().map(|e| e.4.as_str()).collect();
            b_out.insert(id.clone(), json!({ "name": name, "href": format!("/boards/{id}"), "client": client, "sec": mine.iter().map(|e| secs(e.1, e.2, e.3)).sum::<i64>(), "people": people.len() }));
        }
    }
    Ok(json!({ "tasks": t_out, "contracts": c_out, "boards": b_out }))
}

// ───────────── Space ─────────────

pub async fn space(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let v = guard(&state, &me).await?;
    let db = &state.db;
    let vis = load_visible(db, &v).await?;
    let Some((s, level)) = vis.spaces.iter().find(|(s, _)| s.id == id && !s.is_private).cloned() else { return Err(ApiError::forbidden(NO_SPACE)) };
    let board: Option<(String, String, Option<String>)> = match &s.board_id { Some(b) => sqlx::query_as(r#"select id, name, client from "Board" where id = $1"#).bind(b).fetch_optional(db).await?, None => None };
    let users: Vec<(String, String, String, Option<String>)> = sqlx::query_as(r#"select id, name, email, title from "User" where active and role <> 'CLIENT'"#).fetch_all(db).await?;
    let (description, client_shared, client_org, client_access): (Option<String>, bool, Option<String>, String) =
        sqlx::query_as(r#"select description, "clientShared", "clientOrgId", "clientAccess" from "NoteSpace" where id = $1"#).bind(&s.id).fetch_one(db).await?;
    let org: Option<(String,)> = match &client_org { Some(o) => sqlx::query_as(r#"select name from "ClientOrg" where id = $1"#).bind(o).fetch_optional(db).await?, None => None };
    let fav: Option<(String,)> = sqlx::query_as(r#"select "spaceId" from "NoteSpaceFavorite" where "userId" = $1 and "spaceId" = $2"#).bind(&v.id).bind(&s.id).fetch_optional(db).await?;
    let sp: Vec<&Page> = vis.pages.iter().filter(|p| p.space_id == s.id).collect();
    let user_name = |id: &str| users.iter().find(|u| u.0 == id).map(|u| u.1.clone()).unwrap_or_else(|| "Someone".into());
    Ok(Json(json!({
        "id": s.id, "name": s.name, "icon": s.icon, "description": description, "level": lv_name(level), "access": s.access, "clientShared": client_shared,
        "clientOrgId": client_org, "clientOrgName": org.map(|o| o.0), "clientAccess": client_access,
        "board": board.map(|b| json!({ "id": b.0, "name": b.1, "client": b.2 })), "ownerId": s.owner_id,
        "members": s.members.iter().filter_map(|(uid, l)| users.iter().find(|u| &u.0 == uid).map(|u| json!({ "id": u.0, "name": u.1, "email": u.2, "title": u.3, "level": lv_name(*l) }))).collect::<Vec<_>>(),
        "pages": sp.iter().map(|p| json!({ "id": p.id, "parentId": p.parent_id, "title": p.title_or(), "icon": p.icon, "updatedAt": iso(p.updated_at), "by": user_name(&p.updated_by) })).collect::<Vec<_>>(),
        "tree": tree(&sp, None), "favorite": fav.is_some(), "boards": boards_list(db).await?, "meId": v.id,
    })))
}

// ───────────── Trash ─────────────

pub async fn trash(State(state): State<Shared>, me: Me) -> ApiResult<Value> {
    let v = guard(&state, &me).await?;
    let db = &state.db;
    let now = util::now();
    // Anything older than 30 days goes for good (subpages, history and comments cascade).
    sqlx::query(r#"delete from "NotePage" where "deletedAt" < $1"#).bind(now - Duration::days(TRASH_DAYS)).execute(db).await?;
    type Row = (String, String, String, NaiveDateTime, Option<String>, Option<String>, Option<NaiveDateTime>, String, bool);
    let rows: Vec<Row> = sqlx::query_as(
        r#"select p.id, p.title, p.icon, p."deletedAt", p."deletedById", p."parentId", pp."deletedAt", s.name, s."isPrivate"
           from "NotePage" p join "NoteSpace" s on s.id = p."spaceId" left join "NotePage" pp on pp.id = p."parentId"
           where p."deletedAt" is not null order by p."deletedAt" desc limit 200"#).fetch_all(db).await?;
    let mut out = vec![];
    for (id, title, icon, deleted_at, by, parent, parent_deleted, space, private) in rows {
        // Only the page that was trashed, not each subpage that went with it.
        if parent.is_some() && parent_deleted == Some(deleted_at) { continue; }
        let Some(r) = resolve_page(db, &v, &id).await? else { continue };
        if r.level < EDIT { continue; }
        let by_name: Option<(String,)> = match &by { Some(b) => sqlx::query_as(r#"select name from "User" where id = $1"#).bind(b).fetch_optional(db).await?, None => None };
        let days = (TRASH_DAYS - (now - deleted_at).num_days()).max(0);
        out.push(json!({
            "id": id, "title": if title.is_empty() { "Untitled".into() } else { title }, "icon": icon,
            "space": if private { "Private".to_string() } else { space }, "deletedAt": iso(deleted_at),
            "deletedBy": by_name.map(|n| n.0).unwrap_or_else(|| "Someone".into()), "daysLeft": days, "canPurge": r.level >= FULL,
        }));
    }
    Ok(Json(json!({ "rows": out })))
}

// ───────────── Updates ─────────────

fn mention_plain(s: &str) -> String {
    inline_tokens(s).into_iter().map(|t| match t {
        Tok::Mention(n) => format!("@{n}"),
        Tok::Text(x) => x,
        Tok::Task(n, id) => format!("#[{n}](t:{id})"),
        Tok::Link(t, u) => format!("[{t}]({u})"),
        Tok::Bold(x) => format!("**{x}**"),
        Tok::Strike(x) => format!("~~{x}~~"),
        Tok::Code(x) => format!("`{x}`"),
        Tok::Italic(x) => format!("*{x}*"),
    }).collect()
}

pub async fn updates(State(state): State<Shared>, me: Me) -> ApiResult<Value> {
    let v = guard(&state, &me).await?;
    let db = &state.db;
    let vis = load_visible(db, &v).await?;
    let ids: Vec<String> = vis.pages.iter().map(|p| p.id.clone()).collect();
    let since = updates_since(db, &v.id).await?;
    let from = util::now() - Duration::days(30);
    let versions: Vec<(String, String, String, NaiveDateTime, i32)> = sqlx::query_as(
        r#"select id, "pageId", "editedById", "createdAt", version from "NotePageVersion" where "pageId" = any($1) and "editedById" <> $2 and "createdAt" > $3 order by "createdAt" desc limit 60"#)
        .bind(&ids).bind(&v.id).bind(from).fetch_all(db).await?;
    let comments: Vec<(String, String, String, NaiveDateTime, String)> = sqlx::query_as(
        r#"select id, "pageId", "authorId", "createdAt", body from "NoteComment" where "pageId" = any($1) and "authorId" <> $2 and "createdAt" > $3 order by "createdAt" desc limit 60"#)
        .bind(&ids).bind(&v.id).bind(from).fetch_all(db).await?;
    let uids: Vec<String> = versions.iter().map(|x| x.2.clone()).chain(comments.iter().map(|x| x.2.clone())).collect();
    let users: Vec<(String, String)> = sqlx::query_as(r#"select id, name from "User" where id = any($1)"#).bind(&uids).fetch_all(db).await?;
    // (id, kind, at, pageId, userId, text)
    let mut items: Vec<(String, &str, NaiveDateTime, String, String, String)> = versions.into_iter()
        .map(|(id, p, u, at, ver)| (format!("v-{id}"), "edit", at, p, u, if ver == 1 { "created".into() } else { "edited".into() }))
        .chain(comments.into_iter().map(|(id, p, u, at, body)| (format!("c-{id}"), "comment", at, p, u, clip(&mention_plain(&body), 160))))
        .collect();
    items.sort_by(|a, b| b.2.cmp(&a.2));
    // One row per person/page/day for edits.
    let mut seen = HashSet::new();
    let by_id: HashMap<&str, &Page> = vis.pages.iter().map(|p| (p.id.as_str(), p)).collect();
    let rows: Vec<Value> = items.into_iter().filter(|i| i.1 != "edit" || seen.insert((i.4.clone(), i.3.clone(), crate::shared::local_date(i.2)))).take(80)
        .filter_map(|(id, kind, at, pid, uid, text)| {
            let p = by_id.get(pid.as_str())?;
            Some(json!({
                "id": id, "kind": kind, "at": iso(at), "unread": at > since, "text": text,
                "page": { "id": p.id, "title": p.title_or(), "icon": p.icon },
                "user": { "name": users.iter().find(|u| u.0 == uid).map(|u| u.1.clone()).unwrap_or_else(|| "Former teammate".into()) },
            }))
        }).collect();
    Ok(Json(json!({ "items": rows })))
}

pub async fn updates_seen(State(state): State<Shared>, me: Me) -> ApiResult<Value> {
    let v = guard(&state, &me).await?;
    sqlx::query(r#"insert into "NoteUserState" ("userId", "updatesSeenAt") values ($1, $2) on conflict ("userId") do update set "updatesSeenAt" = excluded."updatesSeenAt""#)
        .bind(&v.id).bind(util::now()).execute(&state.db).await?;
    Ok(Json(json!({ "ok": true })))
}

// ───────────── Search ─────────────

#[derive(Deserialize)]
pub struct Q { #[serde(default)] q: String }

fn find_ci(hay: &[char], needle: &[char]) -> Option<usize> {
    if needle.is_empty() || needle.len() > hay.len() { return None; }
    (0..=hay.len() - needle.len()).find(|&i| hay[i..i + needle.len()] == needle[..])
}
fn lower_chars(s: &str) -> Vec<char> { s.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect() }

async fn search_hits(db: &sqlx::PgPool, v: &V, q: &str) -> Result<Vec<Value>, ApiError> {
    let term: String = clip(q, 80).trim().to_string();
    if term.is_empty() { return Ok(vec![]); }
    let needle = lower_chars(&term);
    let vis = load_visible(db, v).await?;
    let ids: Vec<String> = vis.pages.iter().map(|p| p.id.clone()).collect();
    let texts: Vec<(String, String)> = sqlx::query_as(r#"select id, "plainText" from "NotePage" where id = any($1)"#).bind(&ids).fetch_all(db).await?;
    let text_of: HashMap<&str, &str> = texts.iter().map(|t| (t.0.as_str(), t.1.as_str())).collect();
    let by_id: HashMap<&str, &Page> = vis.pages.iter().map(|p| (p.id.as_str(), p)).collect();
    let mut hits: Vec<(u8, Value)> = vec![];
    for p in &vis.pages {
        let title = lower_chars(&p.title_or());
        let body: Vec<char> = text_of.get(p.id.as_str()).copied().unwrap_or("").chars().collect();
        let body_l: Vec<char> = body.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();
        let ti = find_ci(&title, &needle);
        let bi = find_ci(&body_l, &needle);
        if ti.is_none() && bi.is_none() { continue; }
        let snippet = bi.map(|b| {
            let s: String = body[b.saturating_sub(40)..(b + 80).min(body.len())].iter().collect();
            s.split_whitespace().collect::<Vec<_>>().join(" ")
        });
        let score = match ti { Some(0) => 0, Some(_) => 1, None => 2 };
        hits.push((score, json!({ "id": p.id, "title": p.title_or(), "icon": p.icon, "path": path_of(p, &vis.spaces, &by_id), "snippet": snippet })));
    }
    hits.sort_by_key(|h| h.0);
    Ok(hits.into_iter().take(20).map(|h| h.1).collect())
}

pub async fn search(State(state): State<Shared>, me: Me, Query(q): Query<Q>) -> ApiResult<Value> {
    let v = guard(&state, &me).await?;
    Ok(Json(json!({ "hits": search_hits(&state.db, &v, &q.q).await? })))
}

/// Add people to a space: active teammates by name or email.
pub async fn candidates(State(state): State<Shared>, me: Me, Query(q): Query<Q>) -> ApiResult<Value> {
    guard(&state, &me).await?;
    let term = clip(&q.q, 80).trim().to_string();
    if term.is_empty() { return Ok(Json(json!({ "people": [] }))); }
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        r#"select id, name, email from "User" where active and role <> 'CLIENT' and (strpos(name, $1) > 0 or strpos(email, $1) > 0) order by name limit 6"#)
        .bind(&term).fetch_all(&state.db).await?;
    Ok(Json(json!({ "people": rows.into_iter().map(|(id, name, email)| json!({ "id": id, "name": name, "email": email })).collect::<Vec<_>>() })))
}

// ───────────── Page actions ─────────────

async fn ensure_private_space(db: &sqlx::PgPool, uid: &str) -> Result<String, ApiError> {
    let s: Option<(String,)> = sqlx::query_as(r#"select id from "NoteSpace" where "ownerId" = $1 and "isPrivate" and "deletedAt" is null order by "createdAt" limit 1"#).bind(uid).fetch_optional(db).await?;
    if let Some((id,)) = s { return Ok(id); }
    let id = util::new_id();
    let now = util::now();
    sqlx::query(r#"insert into "NoteSpace" (id, name, icon, "ownerId", "isPrivate", access, position, "createdAt", "updatedAt") values ($1, 'Private', '🔒', $2, true, 'RESTRICTED', 0, $3, $3)"#)
        .bind(&id).bind(uid).bind(now).execute(db).await?;
    Ok(id)
}

async fn next_position(db: &sqlx::PgPool, space: &str, parent: Option<&str>) -> Result<i32, ApiError> {
    let last: Option<(i32,)> = sqlx::query_as(r#"select position from "NotePage" where "spaceId" = $1 and "parentId" is not distinct from $2 order by position desc limit 1"#)
        .bind(space).bind(parent).fetch_optional(db).await?;
    Ok(last.map(|l| l.0).unwrap_or(0) + 1000)
}

#[allow(clippy::too_many_arguments)]
async fn insert_page(db: &sqlx::PgPool, uid: &str, space: &str, parent: Option<&str>, title: &str, icon: &str, blocks: &[Value], status: Option<&str>,
                     cover: Option<&str>, tags: Option<&str>, board: Option<&str>, position: i32) -> Result<String, ApiError> {
    let id = util::new_id();
    let now = util::now();
    let content = Value::Array(blocks.to_vec()).to_string();
    let mut tx = db.begin().await?;
    sqlx::query(r#"insert into "NotePage" (id, "spaceId", "parentId", title, icon, cover, content, "plainText", version, status, tags, "boardId", "ownerId", "createdById", "updatedById", position, "createdAt", "updatedAt")
                   values ($1, $2, $3, $4, $5, $6, $7, $8, 1, $9, $10, $11, $12, $12, $12, $13, $14, $14)"#)
        .bind(&id).bind(space).bind(parent).bind(title).bind(icon).bind(cover).bind(&content).bind(blocks_to_plain(blocks)).bind(status).bind(tags).bind(board)
        .bind(uid).bind(position).bind(now).execute(&mut *tx).await?;
    sqlx::query(r#"insert into "NotePageVersion" (id, "pageId", version, title, icon, content, "editedById", "createdAt") values ($1, $2, 1, $3, $4, $5, $6, $7)"#)
        .bind(util::new_id()).bind(&id).bind(title).bind(icon).bind(&content).bind(uid).bind(now).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(id)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewPage { space_id: Option<String>, parent_id: Option<String>, template: Option<String>, #[serde(default)] private: bool, title: Option<String> }

async fn create_page_inner(db: &sqlx::PgPool, v: &V, p: NewPage) -> Result<String, ApiError> {
    let _ = p.private; // no space and no parent = the caller's private space
    let (space, parent) = if let Some(pid) = p.parent_id.filter(|x| !x.is_empty()) {
        let r = require_page(db, v, &pid, EDIT, false).await?;
        (r.page.space_id.clone(), Some(r.page.id.clone()))
    } else if let Some(sid) = p.space_id.filter(|x| !x.is_empty()) {
        require_space(db, v, &sid, EDIT).await?;
        (sid, None)
    } else { (ensure_private_space(db, &v.id).await?, None) };
    let tpl = p.template.as_deref().and_then(|k| TEMPLATES.iter().find(|t| t.key == k));
    let blocks = match tpl { Some(t) => template_blocks(t.key), None => vec![json!({ "id": new_block_id(), "type": "p", "text": "" })] };
    let title = clip(p.title.as_deref().or(tpl.map(|t| t.title)).unwrap_or(""), 200);
    let board: Option<(Option<String>,)> = sqlx::query_as(r#"select "boardId" from "NoteSpace" where id = $1"#).bind(&space).fetch_optional(db).await?;
    let pos = next_position(db, &space, parent.as_deref()).await?;
    insert_page(db, &v.id, &space, parent.as_deref(), &title, tpl.map(|t| t.icon).unwrap_or("📄"), &blocks, tpl.map(|_| "DRAFT"), None, None,
                board.and_then(|b| b.0).as_deref(), pos).await
}

pub async fn create_page(State(state): State<Shared>, me: Me, Json(p): Json<NewPage>) -> ApiResult<Value> {
    let v = guard(&state, &me).await?;
    if p.title.as_ref().is_some_and(|t| t.chars().count() > 200) { return Err(ApiError::bad("Titles can be up to 200 characters.")); }
    let id = create_page_inner(&state.db, &v, p).await?;
    Ok(Json(json!({ "id": id })))
}

async fn descendants(db: &sqlx::PgPool, root: &str) -> Result<Vec<String>, ApiError> {
    let mut out = vec![];
    let mut frontier = vec![root.to_string()];
    for _ in 0..32 {
        if frontier.is_empty() { break; }
        let kids: Vec<(String,)> = sqlx::query_as(r#"select id from "NotePage" where "parentId" = any($1)"#).bind(&frontier).fetch_all(db).await?;
        frontier = kids.into_iter().map(|k| k.0).collect();
        out.extend(frontier.iter().cloned());
    }
    Ok(out)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveBody { space_id: String, parent_id: Option<String> }

pub async fn move_page(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<MoveBody>) -> ApiResult<Value> {
    let v = guard(&state, &me).await?;
    let db = &state.db;
    let r = require_page(db, &v, &id, FULL, false).await?;
    require_space(db, &v, &b.space_id, EDIT).await?;
    let parent = b.parent_id.filter(|x| !x.is_empty());
    if let Some(pid) = &parent {
        let par = require_page(db, &v, pid, EDIT, false).await?;
        if par.page.space_id != b.space_id { return Err(ApiError::bad("Pick a page in that space")); }
        if pid == &r.page.id || descendants(db, &r.page.id).await?.contains(pid) { return Err(ApiError::bad("A page can’t move inside itself")); }
    }
    let mut ids = vec![r.page.id.clone()];
    ids.extend(descendants(db, &r.page.id).await?);
    let now = util::now();
    let mut tx = db.begin().await?;
    sqlx::query(r#"update "NotePage" set "parentId" = $2, position = $3, "updatedAt" = $4 where id = $1"#)
        .bind(&r.page.id).bind(&parent).bind((chrono::Utc::now().timestamp_millis() % 1_000_000_000) as i32).bind(now).execute(&mut *tx).await?;
    sqlx::query(r#"update "NotePage" set "spaceId" = $2, "updatedAt" = $3 where id = any($1)"#).bind(&ids).bind(&b.space_id).bind(now).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn move_targets(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let v = guard(&state, &me).await?;
    let db = &state.db;
    let r = require_page(db, &v, &id, FULL, false).await?;
    let vis = load_visible(db, &v).await?;
    let mut banned: HashSet<String> = descendants(db, &r.page.id).await?.into_iter().collect();
    banned.insert(r.page.id.clone());
    let editable: Vec<&Page> = vis.pages.iter().filter(|p| p.level >= EDIT && !banned.contains(&p.id)).collect();
    fn depth_of(id: Option<&str>, editable: &[&Page], d: usize) -> usize {
        match id.and_then(|i| editable.iter().find(|p| p.id == i)) { Some(p) if d < 10 => depth_of(p.parent_id.as_deref(), editable, d + 1), _ => d }
    }
    fn order(space: &str, parent: Option<&str>, editable: &[&Page], out: &mut Vec<Value>) {
        for p in editable.iter().filter(|p| p.space_id == space && p.parent_id.as_deref() == parent) {
            out.push(json!({ "id": p.id, "title": p.title_or(), "depth": depth_of(p.parent_id.as_deref(), editable, 0) }));
            order(space, Some(&p.id), editable, out);
        }
    }
    let spaces: Vec<Value> = vis.spaces.iter().filter(|(s, l)| *l >= EDIT && (!s.is_private || s.owner_id == v.id)).map(|(s, _)| {
        let mut pages = vec![];
        order(&s.id, None, &editable, &mut pages);
        json!({ "id": s.id, "name": if s.is_private { "Private".to_string() } else { s.name.clone() }, "icon": s.icon, "pages": pages, "current": s.id == r.page.space_id })
    }).collect();
    Ok(Json(json!({ "spaces": spaces })))
}

pub async fn duplicate_page(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let v = guard(&state, &me).await?;
    let db = &state.db;
    let r = require_page(db, &v, &id, VIEW, false).await?;
    match &r.page.parent_id { Some(pid) => { require_page(db, &v, pid, EDIT, false).await?; } None => { require_space(db, &v, &r.page.space_id, EDIT).await?; } }
    type Src = (String, Option<String>, Option<String>, Option<String>, Option<String>, i32);
    let (content, cover, status, tags, board, position): Src = sqlx::query_as(r#"select content, cover, status, tags, "boardId", position from "NotePage" where id = $1"#).bind(&r.page.id).fetch_one(db).await?;
    let blocks: Vec<Value> = parse_blocks(&content).into_iter().map(|mut b| { b["id"] = json!(new_block_id()); b }).collect();
    let title = clip(&format!("{} (copy)", r.page.title_or()), 200);
    let new_id = insert_page(db, &v.id, &r.page.space_id, r.page.parent_id.as_deref(), &title, &r.page.icon, &blocks, status.as_deref(), cover.as_deref(), tags.as_deref(), board.as_deref(), position + 1).await?;
    Ok(Json(json!({ "id": new_id })))
}

/// Move to Trash with its subpages (restorable for 30 days).
pub async fn trash_page(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let v = guard(&state, &me).await?;
    let db = &state.db;
    let r = require_page(db, &v, &id, EDIT, false).await?;
    let mut ids = vec![r.page.id.clone()];
    ids.extend(descendants(db, &r.page.id).await?);
    let now = util::now();
    sqlx::query(r#"update "NotePage" set "deletedAt" = $2, "deletedById" = $3, "updatedAt" = $2 where id = any($1) and "deletedAt" is null"#)
        .bind(&ids).bind(now).bind(&v.id).execute(db).await?;
    Ok(Json(json!({ "id": r.page.id, "title": r.page.title_or() })))
}

pub async fn restore_page(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let v = guard(&state, &me).await?;
    let db = &state.db;
    let r = require_page(db, &v, &id, EDIT, true).await?;
    let Some(deleted_at) = r.page.deleted_at else { return Ok(Json(json!({ "id": r.page.id }))) };
    let mut ids = vec![r.page.id.clone()];
    ids.extend(descendants(db, &r.page.id).await?);
    // Restore what was trashed together; with the parent still in Trash, the page goes to the top of its space.
    let parent_gone = match &r.page.parent_id {
        Some(pid) => sqlx::query_as::<_, (Option<NaiveDateTime>,)>(r#"select "deletedAt" from "NotePage" where id = $1"#).bind(pid).fetch_optional(db).await?.is_some_and(|x| x.0.is_some()),
        None => false,
    };
    let now = util::now();
    let mut tx = db.begin().await?;
    sqlx::query(r#"update "NotePage" set "deletedAt" = null, "deletedById" = null, "updatedAt" = $3 where id = any($1) and "deletedAt" = $2"#)
        .bind(&ids).bind(deleted_at).bind(now).execute(&mut *tx).await?;
    if parent_gone { sqlx::query(r#"update "NotePage" set "parentId" = null, "updatedAt" = $2 where id = $1"#).bind(&r.page.id).bind(now).execute(&mut *tx).await?; }
    tx.commit().await?;
    Ok(Json(json!({ "id": r.page.id })))
}

pub async fn delete_forever(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let v = guard(&state, &me).await?;
    let db = &state.db;
    let r = require_page(db, &v, &id, FULL, true).await?;
    if r.page.deleted_at.is_none() { return Err(ApiError::bad("Move the page to Trash first")); }
    sqlx::query(r#"delete from "NotePage" where id = $1"#).bind(&r.page.id).execute(db).await?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn favorite_page(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let v = guard(&state, &me).await?;
    let db = &state.db;
    let r = require_page(db, &v, &id, VIEW, false).await?;
    let gone = sqlx::query(r#"delete from "NoteFavorite" where "userId" = $1 and "pageId" = $2"#).bind(&v.id).bind(&r.page.id).execute(db).await?.rows_affected();
    if gone == 0 {
        sqlx::query(r#"insert into "NoteFavorite" ("userId", "pageId", "createdAt") values ($1, $2, $3)"#).bind(&v.id).bind(&r.page.id).bind(util::now()).execute(db).await?;
    }
    Ok(Json(json!({ "favorite": gone == 0 })))
}

// ───────────── Spaces ─────────────

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpaceBody { name: Option<String>, icon: Option<String>, description: Option<String>, board_id: Option<String>, access: Option<String> }

struct SpaceIn { name: Option<String>, icon: Option<String>, description: Option<String>, board_id: Option<Option<String>>, access: Option<String> }

async fn check_space(db: &sqlx::PgPool, b: SpaceBody) -> Result<SpaceIn, ApiError> {
    let name = b.name.map(|n| n.trim().to_string());
    if let Some(n) = &name { if n.is_empty() || n.chars().count() > 80 { return Err(ApiError::bad("Give the space a name (up to 80 characters).")); } }
    let icon = b.icon.map(|i| i.trim().to_string());
    if let Some(i) = &icon { if i.is_empty() || i.chars().count() > 16 { return Err(ApiError::bad("Pick an emoji for the icon.")); } }
    if b.description.as_ref().is_some_and(|d| d.chars().count() > 300) { return Err(ApiError::bad("The description can be up to 300 characters.")); }
    if let Some(a) = &b.access { if !matches!(a.as_str(), "EDIT" | "VIEW" | "RESTRICTED") { return Err(ApiError::bad("Pick who can see the space.")); } }
    let board_id = b.board_id.map(|x| if x.is_empty() { None } else { Some(x) });
    if let Some(Some(bid)) = &board_id {
        let ok: Option<(String,)> = sqlx::query_as(r#"select id from "Board" where id = $1"#).bind(bid).fetch_optional(db).await?;
        if ok.is_none() { return Err(ApiError::bad("That board no longer exists.")); }
    }
    Ok(SpaceIn { name, icon, description: b.description, board_id, access: b.access })
}

pub async fn create_space(State(state): State<Shared>, me: Me, Json(b): Json<SpaceBody>) -> ApiResult<Value> {
    let v = guard(&state, &me).await?;
    let db = &state.db;
    let p = check_space(db, b).await?;
    let (Some(name), Some(icon), Some(access)) = (p.name, p.icon, p.access) else { return Err(ApiError::bad("Give the space a name, an icon and who can see it.")) };
    let last: Option<(i32,)> = sqlx::query_as(r#"select position from "NoteSpace" where not "isPrivate" order by position desc limit 1"#).fetch_optional(db).await?;
    let id = util::new_id();
    let now = util::now();
    let mut tx = db.begin().await?;
    sqlx::query(r#"insert into "NoteSpace" (id, name, icon, description, "boardId", "ownerId", "isPrivate", access, position, "createdAt", "updatedAt") values ($1, $2, $3, $4, $5, $6, false, $7, $8, $9, $9)"#)
        .bind(&id).bind(&name).bind(&icon).bind(&p.description).bind(p.board_id.flatten()).bind(&v.id).bind(&access).bind(last.map(|l| l.0).unwrap_or(0) + 1000).bind(now)
        .execute(&mut *tx).await?;
    sqlx::query(r#"insert into "NoteSpaceMember" ("spaceId", "userId", level, "addedAt") values ($1, $2, 'FULL', $3)"#).bind(&id).bind(&v.id).bind(now).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "id": id })))
}

pub async fn update_space(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<SpaceBody>) -> ApiResult<Value> {
    let v = guard(&state, &me).await?;
    let db = &state.db;
    let (s, _) = require_space(db, &v, &id, FULL).await?;
    if s.is_private { return Err(ApiError::bad("Your private space can’t be renamed or shared")); }
    let p = check_space(db, b).await?;
    sqlx::query(r#"update "NoteSpace" set name = coalesce($2, name), icon = coalesce($3, icon), description = case when $4 then $5 else description end,
                   "boardId" = case when $6 then $7 else "boardId" end, access = coalesce($8, access), "updatedAt" = $9 where id = $1"#)
        .bind(&s.id).bind(&p.name).bind(&p.icon).bind(p.description.is_some()).bind(&p.description)
        .bind(p.board_id.is_some()).bind(p.board_id.clone().flatten()).bind(&p.access).bind(util::now()).execute(db).await?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn favorite_space(State(state): State<Shared>, me: Me, Path(id): Path<String>) -> ApiResult<Value> {
    let v = guard(&state, &me).await?;
    let db = &state.db;
    let (s, _) = require_space(db, &v, &id, VIEW).await?;
    let gone = sqlx::query(r#"delete from "NoteSpaceFavorite" where "userId" = $1 and "spaceId" = $2"#).bind(&v.id).bind(&s.id).execute(db).await?.rows_affected();
    if gone == 0 {
        sqlx::query(r#"insert into "NoteSpaceFavorite" ("userId", "spaceId", "createdAt") values ($1, $2, $3)"#).bind(&v.id).bind(&s.id).bind(util::now()).execute(db).await?;
    }
    Ok(Json(json!({ "favorite": gone == 0 })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemberBody { user_id: String, level: Option<String> }

pub async fn space_member(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<MemberBody>) -> ApiResult<Value> {
    let v = guard(&state, &me).await?;
    let db = &state.db;
    let (s, _) = require_space(db, &v, &id, FULL).await?;
    if s.is_private { return Err(ApiError::bad("Your private space can’t be shared")); }
    let target: Option<(String,)> = sqlx::query_as(r#"select id from "User" where id = $1 and active"#).bind(&b.user_id).fetch_optional(db).await?;
    let Some((tid,)) = target else { return Err(ApiError::bad("That person isn’t in the workspace")) };
    if tid == s.owner_id && b.level.as_deref() != Some("FULL") { return Err(ApiError::bad("The space owner always has full access")); }
    match b.level {
        None => { sqlx::query(r#"delete from "NoteSpaceMember" where "spaceId" = $1 and "userId" = $2"#).bind(&s.id).bind(&tid).execute(db).await?; }
        Some(l) => {
            if !matches!(l.as_str(), "FULL" | "EDIT" | "COMMENT" | "VIEW") { return Err(ApiError::bad("Pick an access level.")); }
            sqlx::query(r#"insert into "NoteSpaceMember" ("spaceId", "userId", level, "addedAt") values ($1, $2, $3, $4) on conflict ("spaceId", "userId") do update set level = excluded.level"#)
                .bind(&s.id).bind(&tid).bind(&l).bind(util::now()).execute(db).await?;
        }
    }
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct OnBody { on: bool }

pub async fn space_client_shared(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<OnBody>) -> ApiResult<Value> {
    let v = guard(&state, &me).await?;
    let (s, _) = require_space(&state.db, &v, &id, FULL).await?;
    if s.is_private { return Err(ApiError::bad("Your private space can’t be shared")); }
    sqlx::query(r#"update "NoteSpace" set "clientShared" = $2, "updatedAt" = $3 where id = $1"#).bind(&s.id).bind(b.on).bind(util::now()).execute(&state.db).await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct AccessBody { access: String }

pub async fn space_client_access(State(state): State<Shared>, me: Me, Path(id): Path<String>, Json(b): Json<AccessBody>) -> ApiResult<Value> {
    let v = guard(&state, &me).await?;
    let (s, _) = require_space(&state.db, &v, &id, FULL).await?;
    let org: Option<(Option<String>,)> = sqlx::query_as(r#"select "clientOrgId" from "NoteSpace" where id = $1"#).bind(&s.id).fetch_optional(&state.db).await?;
    if org.and_then(|o| o.0).is_none() { return Err(ApiError::bad("This space isn’t shared with a client company")); }
    if !matches!(b.access.as_str(), "EDIT" | "VIEW") { return Err(ApiError::bad("Pick edit or view only.")); }
    sqlx::query(r#"update "NoteSpace" set "clientAccess" = $2, "updatedAt" = $3 where id = $1"#).bind(&s.id).bind(&b.access).bind(util::now()).execute(&state.db).await?;
    Ok(Json(json!({ "ok": true })))
}

// ───────────── Import ─────────────

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportBody { space_id: Option<String>, filename: String, text: String }

pub async fn import(State(state): State<Shared>, me: Me, Json(b): Json<ImportBody>) -> ApiResult<Value> {
    let v = guard(&state, &me).await?;
    let db = &state.db;
    let lower = b.filename.to_lowercase();
    let ext = [".md", ".markdown", ".txt"].into_iter().find(|e| lower.ends_with(e));
    let Some(ext) = ext.filter(|_| b.filename.chars().count() <= 200) else { return Err(ApiError::bad("Import a Markdown (.md) or text (.txt) file")) };
    if b.text.chars().count() > 300_000 { return Err(ApiError::bad("That file is over 300 KB")); }
    let mut blocks = markdown_to_blocks(&b.text);
    let mut title = clip(&b.filename[..b.filename.len() - ext.len()], 200);
    if blocks.first().is_some_and(|f| f["type"] == "h1" && f["text"].as_str().is_some_and(|t| !t.is_empty())) {
        title = clip(blocks[0]["text"].as_str().unwrap_or_default(), 200);
        blocks.remove(0);
    }
    if blocks.is_empty() { blocks.push(json!({ "id": new_block_id(), "type": "p", "text": "" })); }
    let id = create_page_inner(db, &v, NewPage { space_id: b.space_id, parent_id: None, template: None, private: false, title: Some(title) }).await?;
    let content = Value::Array(blocks.clone()).to_string();
    sqlx::query(r#"update "NotePage" set content = $2, "plainText" = $3, status = null, "updatedAt" = $4 where id = $1"#).bind(&id).bind(&content).bind(blocks_to_plain(&blocks)).bind(util::now()).execute(db).await?;
    sqlx::query(r#"update "NotePageVersion" set content = $2 where "pageId" = $1"#).bind(&id).bind(&content).execute(db).await?;
    Ok(Json(json!({ "id": id })))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plain_strips_inline_syntax() {
        assert_eq!(inline_plain("Hi @[Sarah Lee](u:abc1) see #[Fix it](t:t_1) and [docs](https://x.io/a) **bold** *it* `c` ~~s~~"), "Hi Sarah Lee see Fix it and docs bold it c s");
        assert_eq!(inline_plain("2 * 3 * 4"), "2 * 3 * 4");
        assert_eq!(inline_plain("**no end"), "**no end");
    }
    #[test]
    fn markdown_import() {
        let b = markdown_to_blocks("# Title\n\nSome text\nmore\n\n- [x] done\n- item\n1. one\n> quote\n---\n```js\nlet a\n```\n| A | B |\n|---|---|\n| 1 | 2 |");
        let types: Vec<&str> = b.iter().map(|x| x["type"].as_str().unwrap()).collect();
        assert_eq!(types, ["h1", "p", "todo", "bullet", "numbered", "quote", "divider", "code", "table"]);
        assert_eq!(b[1]["text"], "Some text more");
        assert_eq!(b[2]["checked"], true);
        assert_eq!(b[7]["lang"], "js");
        assert_eq!(b[8]["rows"], json!([["A", "B"], ["1", "2"]]));
    }
}

// === search ===
/// ⌘K search (src/lib/actions/search.ts): the first `limit` pages the caller can read whose title (or "Untitled")
/// contains `term`, ignoring case, as (id, title, icon, space is private, space name).
pub(crate) async fn search_visible_pages(db: &sqlx::PgPool, me: &Me, term: &str, limit: usize) -> Result<Vec<(String, String, String, bool, String)>, ApiError> {
    let v = V { id: me.id.clone(), role: me.role.clone() };
    let vis = load_visible(db, &v).await?;
    let t = term.to_lowercase();
    Ok(vis.pages.iter().filter(|p| p.title_or().to_lowercase().contains(&t)).take(limit).map(|p| {
        let space = vis.spaces.iter().find(|(s, _)| s.id == p.space_id).map(|(s, _)| s);
        (p.id.clone(), p.title_or(), p.icon.clone(), space.map(|s| s.is_private).unwrap_or(false), space.map(|s| s.name.clone()).unwrap_or_default())
    }).collect())
}
