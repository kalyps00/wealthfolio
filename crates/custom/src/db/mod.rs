//! Idempotent schema bootstrap and health inspection for `custom_*` SQLite tables.
//!
//! All fork-specific tables live under the `custom_` prefix and are initialized
//! independently of upstream Diesel migrations and `crates/storage-sqlite/src/schema.rs`
//! to prevent merge conflicts during upstream syncs.

use chrono::Utc;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

use crate::bonds::cpi_seed::seed_historical_cpi;
use crate::error::CustomResult;

pub const CUSTOM_SCHEMA_VERSION: i64 = 4;

const SCHEMA_VERSION_KEY: &str = "schema_version";
const UPDATED_AT_KEY: &str = "updated_at";

const INIT_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS custom_meta (
    key TEXT PRIMARY KEY NOT NULL,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS custom_bonds (
    id TEXT PRIMARY KEY NOT NULL,
    series TEXT NOT NULL,
    bond_type TEXT NOT NULL CHECK (bond_type IN ('EDO', 'COI', 'TOS')),
    purchase_date TEXT NOT NULL,
    quantity INTEGER NOT NULL CHECK (quantity > 0),
    purchase_price_per_bond TEXT NOT NULL DEFAULT '100.00',
    first_year_rate_pct TEXT NOT NULL,
    margin_pct TEXT NOT NULL DEFAULT '0.00',
    early_redemption_fee_per_bond TEXT NOT NULL,
    tax_wrapper TEXT NOT NULL DEFAULT 'STANDARD' CHECK (tax_wrapper IN ('STANDARD', 'IKE', 'IKZE')),
    notes TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_custom_bonds_purchase_date
    ON custom_bonds (purchase_date);

CREATE TABLE IF NOT EXISTS custom_cpi_rates (
    year INTEGER NOT NULL,
    month INTEGER NOT NULL CHECK (month BETWEEN 1 AND 12),
    cpi_yoy_pct TEXT NOT NULL,
    source TEXT NOT NULL DEFAULT 'GUS',
    updated_at TEXT NOT NULL,
    PRIMARY KEY (year, month)
);

CREATE TABLE IF NOT EXISTS custom_bond_sync_config (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    enabled INTEGER NOT NULL DEFAULT 0,
    valuation_mode TEXT NOT NULL DEFAULT 'NET_EARLY_REDEMPTION'
        CHECK (valuation_mode IN ('NET_EARLY_REDEMPTION', 'GROSS')),
    asset_id TEXT,
    asset_name TEXT NOT NULL DEFAULT 'Polish Treasury Bonds (EDO/COI/TOS)',
    last_synced_at TEXT,
    last_synced_value TEXT
);

INSERT OR IGNORE INTO custom_bond_sync_config (id, enabled, valuation_mode, asset_name)
VALUES (1, 0, 'NET_EARLY_REDEMPTION', 'Polish Treasury Bonds (EDO/COI/TOS)');

CREATE TABLE IF NOT EXISTS custom_import_batches (
    id TEXT PRIMARY KEY NOT NULL,
    source TEXT NOT NULL,
    filename TEXT NOT NULL,
    account_id TEXT NOT NULL,
    currency TEXT NOT NULL,
    total_rows INTEGER NOT NULL,
    imported_count INTEGER NOT NULL,
    duplicate_count INTEGER NOT NULL,
    warning_count INTEGER NOT NULL,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS custom_imported_rows (
    fingerprint TEXT PRIMARY KEY NOT NULL,
    batch_id TEXT NOT NULL,
    account_id TEXT NOT NULL,
    source TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_custom_imported_rows_account
    ON custom_imported_rows (account_id);

CREATE TABLE IF NOT EXISTS custom_nbp_rates (
    currency TEXT NOT NULL,
    effective_date TEXT NOT NULL,
    mid_rate TEXT NOT NULL,
    table_no TEXT NOT NULL,
    fetched_at TEXT NOT NULL,
    PRIMARY KEY (currency, effective_date)
);

CREATE TABLE IF NOT EXISTS custom_nbp_lookup_cache (
    currency TEXT NOT NULL,
    tx_date TEXT NOT NULL,
    effective_date TEXT NOT NULL,
    PRIMARY KEY (currency, tx_date)
);

CREATE TABLE IF NOT EXISTS custom_tax_accounts (
    account_id TEXT PRIMARY KEY NOT NULL,
    tax_wrapper TEXT NOT NULL DEFAULT 'TAXABLE'
        CHECK (tax_wrapper IN ('TAXABLE', 'IKE', 'IKZE', 'OIPE', 'PPK')),
    notes TEXT,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS custom_tax_loss_carryforward (
    tax_year INTEGER PRIMARY KEY NOT NULL,
    original_loss_pln TEXT NOT NULL,
    used_amount_pln TEXT NOT NULL DEFAULT '0.00',
    notes TEXT,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS custom_wht_treaties (
    country_code TEXT PRIMARY KEY NOT NULL,
    country_name TEXT NOT NULL,
    treaty_cap_pct TEXT NOT NULL,
    notes TEXT,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS custom_stooq_config (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    enabled INTEGER NOT NULL DEFAULT 0,
    updated_at TEXT NOT NULL
);

INSERT OR IGNORE INTO custom_stooq_config (id, enabled, updated_at)
VALUES (1, 0, '2026-01-01T00:00:00Z');

CREATE TABLE IF NOT EXISTS custom_stooq_cache (
    symbol TEXT PRIMARY KEY NOT NULL,
    stooq_symbol TEXT NOT NULL,
    quote_date TEXT NOT NULL,
    close_price TEXT NOT NULL,
    currency TEXT NOT NULL,
    fetched_at TEXT NOT NULL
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
    seed_historical_cpi(conn)?;
    crate::pit38::repo::seed_default_wht_treaties(conn)?;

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
    fn init_schema_creates_custom_tables_and_is_idempotent() {
        let conn = Connection::open_in_memory().expect("in-memory sqlite");

        init_schema(&conn).expect("first init succeeds");
        init_schema(&conn).expect("second init is idempotent");

        let health = check_health(&conn).expect("health check succeeds");
        assert_eq!(health.status, "ok");
        assert_eq!(health.schema_version, CUSTOM_SCHEMA_VERSION);
        assert_eq!(
            health.tables,
            vec![
                "custom_bond_sync_config".to_string(),
                "custom_bonds".to_string(),
                "custom_cpi_rates".to_string(),
                "custom_import_batches".to_string(),
                "custom_imported_rows".to_string(),
                "custom_meta".to_string(),
                "custom_nbp_lookup_cache".to_string(),
                "custom_nbp_rates".to_string(),
                "custom_stooq_cache".to_string(),
                "custom_stooq_config".to_string(),
                "custom_tax_accounts".to_string(),
                "custom_tax_loss_carryforward".to_string(),
                "custom_wht_treaties".to_string(),
            ]
        );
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
