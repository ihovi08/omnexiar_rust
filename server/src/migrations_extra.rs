//! Additive schema changes the Rust build needs on top of the Prisma schema (server/migrations-extra/*.sql).
//!
//! The app applies them itself at startup, so a deploy needs no manual step. Every file must be idempotent
//! (CREATE TABLE / INDEX IF NOT EXISTS, ADD COLUMN IF NOT EXISTS) and must not need a superuser (no CREATE
//! EXTENSION): the app's database role only owns its database.
//!
//! "_MigrationsExtra" records each file's name, SHA-256 and when it was applied. A file whose hash is already
//! recorded is skipped; a new or changed file runs (again: it is idempotent) in one transaction with its record.
//! An advisory lock keeps two starting servers from applying the same file at once.
use sha2::{Digest, Sha256};

const FILES: &[(&str, &str)] = &[
    // === e2ee ===
    ("e2ee.sql", include_str!("../migrations-extra/e2ee.sql")),
    ("comment-edited.sql", include_str!("../migrations-extra/comment-edited.sql")),
];

/// An arbitrary constant for pg_advisory_xact_lock ("omx-mig" in ASCII).
const LOCK: i64 = 0x6f6d_782d_6d69_67;

fn hash(sql: &str) -> String { Sha256::digest(sql.as_bytes()).iter().map(|b| format!("{b:02x}")).collect() }

async fn apply(db: &sqlx::PgPool, name: &str, sql: &str) -> Result<bool, sqlx::Error> {
    let sum = hash(sql);
    let mut tx = db.begin().await?;
    sqlx::query("select pg_advisory_xact_lock($1)").bind(LOCK).execute(&mut *tx).await?;
    let done: Option<String> = sqlx::query_scalar(r#"select "sha256" from "_MigrationsExtra" where "name" = $1"#)
        .bind(name).fetch_optional(&mut *tx).await?;
    if done.as_deref() == Some(sum.as_str()) { return Ok(false); }
    sqlx::raw_sql(sql).execute(&mut *tx).await?;
    sqlx::query(r#"insert into "_MigrationsExtra" ("name", "sha256", "appliedAt") values ($1, $2, now())
        on conflict ("name") do update set "sha256" = excluded."sha256", "appliedAt" = excluded."appliedAt""#)
        .bind(name).bind(&sum).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(true)
}

/// Applies every new or changed file in order. A failure is logged and the server keeps going (the features
/// that need the tables answer with an error until it is fixed); the file is tried again on the next start.
pub async fn run(db: &sqlx::PgPool) {
    let setup = r#"create table if not exists "_MigrationsExtra" (
        "name" text primary key, "sha256" text not null, "appliedAt" timestamp(3) not null default now())"#;
    if let Err(e) = sqlx::raw_sql(setup).execute(db).await {
        eprintln!("[migrations-extra] can't create the record table: {e}");
        return;
    }
    for (name, sql) in FILES {
        match apply(db, name, sql).await {
            Ok(true) => eprintln!("[migrations-extra] applied {name}"),
            Ok(false) => {}
            Err(e) => eprintln!("[migrations-extra] {name} failed: {e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn files_are_additive_and_need_no_superuser() {
        for (name, sql) in super::FILES {
            let s = sql.to_lowercase();
            for bad in ["drop table", "drop column", "create extension", "alter role", "truncate"] {
                assert!(!s.contains(bad), "{name} contains `{bad}`");
            }
            for line in s.lines().map(str::trim) {
                if line.starts_with("create table") || line.starts_with("create index") || line.starts_with("create unique index") {
                    assert!(line.contains("if not exists"), "{name}: `{line}` must say IF NOT EXISTS");
                }
            }
        }
        assert_eq!(super::hash("a").len(), 64);
    }
}
