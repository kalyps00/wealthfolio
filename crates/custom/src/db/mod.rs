//! Idempotent schema bootstrap and health inspection for `custom_*` SQLite tables.
//!
//! All fork-specific tables live under the `custom_` prefix and are initialized
//! independently of upstream Diesel migrations and `crates/storage-sqlite/src/schema.rs`
//! to prevent merge conflicts during upstream syncs.

use chrono::Utc;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

use crate::error::CustomResult;

pub const CUSTOM_SCHEMA_VERSION: i64 = 1;

const SCHEMA_VERSION_KEY: &str = "schema_version";
const UPDATED_AT_KEY: &str = "updated_at";

const INIT_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS custom_meta (
    key TEXT PRIMARY KEY NOT NULL,
    value TEXT NOT NULL
);
"#;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomHealthStatus {
    pub status: String,
    pub schema_version: i64,
    pub tables: Vec<String>,
}

/// Creates or updates all `custom_*` tables in an idempotent manner.
/// Safe to invoke on every server / profile startup after upstream migrations.
pub fn init_schema(conn: &Connection) -> CustomResult<()> {
    conn.execute_batch(INIT_SQL)?;

    let now = Utc::now().to_rfc3339();
    conn.execute(
        "INSERT INTO custom_meta (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![SCHEMA_VERSION_KEY, CUSTOM_SCHEMA_VERSION.to_string()],
    )?;
    conn.execute(
        "INSERT INTO custom_meta (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![UPDATED_AT_KEY, now],
    )?;

    log::debug!(
        "Initialized custom_* SQLite schema (version {})",
        CUSTOM_SCHEMA_VERSION
    );
    Ok(())
}

/// Inspects the `custom_*` tables in the active SQLite database.
pub fn check_health(conn: &Connection) -> CustomResult<CustomHealthStatus> {
    let mut stmt = conn.prepare(
        "SELECT name FROM sqlite_master
         WHERE type = 'table' AND name LIKE 'custom_%'
         ORDER BY name ASC",
    )?;
    let tables = stmt
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;

    let schema_version = if tables.iter().any(|t| t == "custom_meta") {
        let raw: Option<String> = conn
            .query_row(
                "SELECT value FROM custom_meta WHERE key = ?1",
                params![SCHEMA_VERSION_KEY],
                |row| row.get(0),
            )
            .ok();
        raw.and_then(|v| v.parse::<i64>().ok()).unwrap_or(0)
    } else {
        0
    };

    let status = if schema_version == CUSTOM_SCHEMA_VERSION {
        "ok".to_string()
    } else {
        "uninitialized".to_string()
    };

    Ok(CustomHealthStatus {
        status,
        schema_version,
        tables,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn init_schema_creates_custom_meta_and_is_idempotent() {
        let conn = Connection::open_in_memory().expect("in-memory sqlite");

        init_schema(&conn).expect("first init succeeds");
        init_schema(&conn).expect("second init is idempotent");

        let health = check_health(&conn).expect("health check succeeds");
        assert_eq!(health.status, "ok");
        assert_eq!(health.schema_version, CUSTOM_SCHEMA_VERSION);
        assert_eq!(health.tables, vec!["custom_meta".to_string()]);
    }

    #[test]
    fn check_health_reports_uninitialized_on_empty_db() {
        let conn = Connection::open_in_memory().expect("in-memory sqlite");

        let health = check_health(&conn).expect("health check succeeds");
        assert_eq!(health.status, "uninitialized");
        assert_eq!(health.schema_version, 0);
        assert!(health.tables.is_empty());
    }
}
