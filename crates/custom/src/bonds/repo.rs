//! SQLite CRUD operations for `custom_bonds`, `custom_cpi_rates`, and
//! `custom_bond_sync_config`.

use std::str::FromStr;

use chrono::{NaiveDate, Utc};
use rusqlite::{params, Connection};
use rust_decimal::Decimal;
use uuid::Uuid;

use super::models::{
    BondLot, BondSyncConfig, BondSyncValuationMode, BondType, CpiRate, CreateBondInput, TaxWrapper,
    UpdateBondInput, UpdateBondSyncConfigInput, UpsertCpiRateInput,
};
use crate::error::{CustomError, CustomResult};

fn parse_decimal(raw: &str, field: &str) -> CustomResult<Decimal> {
    Decimal::from_str(raw.trim())
        .map_err(|_| CustomError::Validation(format!("Invalid decimal value for {field}: {raw}")))
}

fn parse_date(raw: &str, field: &str) -> CustomResult<NaiveDate> {
    NaiveDate::parse_from_str(raw.trim(), "%Y-%m-%d")
        .map_err(|_| CustomError::Validation(format!("Invalid date for {field}: {raw}")))
}

fn validate_bond_fields(
    series: &str,
    quantity: i64,
    purchase_price_per_bond: Decimal,
    first_year_rate_pct: Decimal,
    margin_pct: Decimal,
    early_redemption_fee_per_bond: Decimal,
) -> CustomResult<String> {
    let normalized_series = series.trim().to_uppercase();
    if normalized_series.is_empty() || normalized_series.len() > 24 {
        return Err(CustomError::Validation(
            "Bond series must be between 1 and 24 characters (e.g. EDO0536)".to_string(),
        ));
    }
    if quantity <= 0 {
        return Err(CustomError::Validation(
            "Quantity must be a positive integer".to_string(),
        ));
    }
    if purchase_price_per_bond <= Decimal::ZERO {
        return Err(CustomError::Validation(
            "Purchase price per bond must be positive".to_string(),
        ));
    }
    if first_year_rate_pct < Decimal::ZERO || first_year_rate_pct > Decimal::new(50, 0) {
        return Err(CustomError::Validation(
            "First year interest rate must be between 0% and 50%".to_string(),
        ));
    }
    if margin_pct < Decimal::ZERO || margin_pct > Decimal::new(25, 0) {
        return Err(CustomError::Validation(
            "Inflation margin must be between 0% and 25%".to_string(),
        ));
    }
    if early_redemption_fee_per_bond < Decimal::ZERO
        || early_redemption_fee_per_bond > Decimal::new(20, 0)
    {
        return Err(CustomError::Validation(
            "Early redemption fee per bond must be between 0.00 and 20.00 PLN".to_string(),
        ));
    }
    Ok(normalized_series)
}

fn map_bond_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<CustomResult<BondLot>> {
    let id: String = row.get(0)?;
    let series: String = row.get(1)?;
    let bond_type_raw: String = row.get(2)?;
    let purchase_date_raw: String = row.get(3)?;
    let quantity: i64 = row.get(4)?;
    let purchase_price_raw: String = row.get(5)?;
    let first_year_rate_raw: String = row.get(6)?;
    let margin_raw: String = row.get(7)?;
    let fee_raw: String = row.get(8)?;
    let tax_wrapper_raw: String = row.get(9)?;
    let notes: Option<String> = row.get(10)?;
    let created_at: String = row.get(11)?;
    let updated_at: String = row.get(12)?;

    let parsed = (|| -> CustomResult<BondLot> {
        Ok(BondLot {
            id,
            series,
            bond_type: BondType::from_str(&bond_type_raw)?,
            purchase_date: parse_date(&purchase_date_raw, "purchase_date")?,
            quantity,
            purchase_price_per_bond: parse_decimal(&purchase_price_raw, "purchase_price_per_bond")?,
            first_year_rate_pct: parse_decimal(&first_year_rate_raw, "first_year_rate_pct")?,
            margin_pct: parse_decimal(&margin_raw, "margin_pct")?,
            early_redemption_fee_per_bond: parse_decimal(
                &fee_raw,
                "early_redemption_fee_per_bond",
            )?,
            tax_wrapper: TaxWrapper::from_str(&tax_wrapper_raw)?,
            notes,
            created_at,
            updated_at,
        })
    })();

    Ok(parsed)
}

pub fn list_bonds(conn: &Connection) -> CustomResult<Vec<BondLot>> {
    let mut stmt = conn.prepare(
        "SELECT id, series, bond_type, purchase_date, quantity, purchase_price_per_bond,
                first_year_rate_pct, margin_pct, early_redemption_fee_per_bond,
                tax_wrapper, notes, created_at, updated_at
         FROM custom_bonds
         ORDER BY purchase_date DESC, series ASC",
    )?;
    let rows = stmt.query_map([], map_bond_row)?;
    let mut lots = Vec::new();
    for row in rows {
        lots.push(row??);
    }
    Ok(lots)
}

pub fn create_bond(conn: &Connection, input: CreateBondInput) -> CustomResult<BondLot> {
    let series = validate_bond_fields(
        &input.series,
        input.quantity,
        input.purchase_price_per_bond,
        input.first_year_rate_pct,
        input.margin_pct,
        input.early_redemption_fee_per_bond,
    )?;

    let id = Uuid::now_v7().to_string();
    let now = Utc::now().to_rfc3339();
    let margin = if input.bond_type.is_inflation_indexed() {
        input.margin_pct
    } else {
        Decimal::ZERO
    };
    let notes = input
        .notes
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    conn.execute(
        "INSERT INTO custom_bonds (
            id, series, bond_type, purchase_date, quantity, purchase_price_per_bond,
            first_year_rate_pct, margin_pct, early_redemption_fee_per_bond,
            tax_wrapper, notes, created_at, updated_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        params![
            id,
            series,
            input.bond_type.as_str(),
            input.purchase_date.format("%Y-%m-%d").to_string(),
            input.quantity,
            input.purchase_price_per_bond.to_string(),
            input.first_year_rate_pct.to_string(),
            margin.to_string(),
            input.early_redemption_fee_per_bond.to_string(),
            input.tax_wrapper.as_str(),
            notes,
            now,
            now,
        ],
    )?;

    Ok(BondLot {
        id,
        series,
        bond_type: input.bond_type,
        purchase_date: input.purchase_date,
        quantity: input.quantity,
        purchase_price_per_bond: input.purchase_price_per_bond,
        first_year_rate_pct: input.first_year_rate_pct,
        margin_pct: margin,
        early_redemption_fee_per_bond: input.early_redemption_fee_per_bond,
        tax_wrapper: input.tax_wrapper,
        notes,
        created_at: now.clone(),
        updated_at: now,
    })
}

pub fn update_bond(
    conn: &Connection,
    id: &str,
    input: UpdateBondInput,
) -> CustomResult<Option<BondLot>> {
    let series = validate_bond_fields(
        &input.series,
        input.quantity,
        input.purchase_price_per_bond,
        input.first_year_rate_pct,
        input.margin_pct,
        input.early_redemption_fee_per_bond,
    )?;

    let existing_created_at: Option<String> = conn
        .query_row(
            "SELECT created_at FROM custom_bonds WHERE id = ?1",
            params![id],
            |row| row.get(0),
        )
        .ok();

    let Some(created_at) = existing_created_at else {
        return Ok(None);
    };

    let now = Utc::now().to_rfc3339();
    let margin = if input.bond_type.is_inflation_indexed() {
        input.margin_pct
    } else {
        Decimal::ZERO
    };
    let notes = input
        .notes
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    conn.execute(
        "UPDATE custom_bonds
         SET series = ?2,
             bond_type = ?3,
             purchase_date = ?4,
             quantity = ?5,
             purchase_price_per_bond = ?6,
             first_year_rate_pct = ?7,
             margin_pct = ?8,
             early_redemption_fee_per_bond = ?9,
             tax_wrapper = ?10,
             notes = ?11,
             updated_at = ?12
         WHERE id = ?1",
        params![
            id,
            series,
            input.bond_type.as_str(),
            input.purchase_date.format("%Y-%m-%d").to_string(),
            input.quantity,
            input.purchase_price_per_bond.to_string(),
            input.first_year_rate_pct.to_string(),
            margin.to_string(),
            input.early_redemption_fee_per_bond.to_string(),
            input.tax_wrapper.as_str(),
            notes,
            now,
        ],
    )?;

    Ok(Some(BondLot {
        id: id.to_string(),
        series,
        bond_type: input.bond_type,
        purchase_date: input.purchase_date,
        quantity: input.quantity,
        purchase_price_per_bond: input.purchase_price_per_bond,
        first_year_rate_pct: input.first_year_rate_pct,
        margin_pct: margin,
        early_redemption_fee_per_bond: input.early_redemption_fee_per_bond,
        tax_wrapper: input.tax_wrapper,
        notes,
        created_at,
        updated_at: now,
    }))
}

pub fn delete_bond(conn: &Connection, id: &str) -> CustomResult<bool> {
    let affected = conn.execute("DELETE FROM custom_bonds WHERE id = ?1", params![id])?;
    Ok(affected > 0)
}

pub fn list_cpi_rates(conn: &Connection) -> CustomResult<Vec<CpiRate>> {
    let mut stmt = conn.prepare(
        "SELECT year, month, cpi_yoy_pct, source, updated_at
         FROM custom_cpi_rates
         ORDER BY year DESC, month DESC",
    )?;
    let rows = stmt.query_map([], |row| {
        let year: i32 = row.get(0)?;
        let month: u32 = row.get(1)?;
        let raw_rate: String = row.get(2)?;
        let source: String = row.get(3)?;
        let updated_at: String = row.get(4)?;
        Ok((year, month, raw_rate, source, updated_at))
    })?;

    let mut rates = Vec::new();
    for row in rows {
        let (year, month, raw_rate, source, updated_at) = row?;
        rates.push(CpiRate {
            year,
            month,
            cpi_yoy_pct: parse_decimal(&raw_rate, "cpi_yoy_pct")?,
            source,
            updated_at,
        });
    }
    Ok(rates)
}

pub fn upsert_cpi_rate(conn: &Connection, input: UpsertCpiRateInput) -> CustomResult<CpiRate> {
    if !(2000..=2100).contains(&input.year) {
        return Err(CustomError::Validation(
            "CPI year must be between 2000 and 2100".to_string(),
        ));
    }
    if !(1..=12).contains(&input.month) {
        return Err(CustomError::Validation(
            "CPI month must be between 1 and 12".to_string(),
        ));
    }
    if input.cpi_yoy_pct < Decimal::new(-20, 0) || input.cpi_yoy_pct > Decimal::new(100, 0) {
        return Err(CustomError::Validation(
            "CPI y/y rate must be between -20% and 100%".to_string(),
        ));
    }

    let source = {
        let trimmed = input.source.trim();
        if trimmed.is_empty() {
            "GUS".to_string()
        } else {
            trimmed.to_string()
        }
    };
    let now = Utc::now().to_rfc3339();

    conn.execute(
        "INSERT INTO custom_cpi_rates (year, month, cpi_yoy_pct, source, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(year, month) DO UPDATE SET
           cpi_yoy_pct = excluded.cpi_yoy_pct,
           source = excluded.source,
           updated_at = excluded.updated_at",
        params![
            input.year,
            input.month,
            input.cpi_yoy_pct.to_string(),
            source,
            now,
        ],
    )?;

    Ok(CpiRate {
        year: input.year,
        month: input.month,
        cpi_yoy_pct: input.cpi_yoy_pct,
        source,
        updated_at: now,
    })
}

pub fn delete_cpi_rate(conn: &Connection, year: i32, month: u32) -> CustomResult<bool> {
    let affected = conn.execute(
        "DELETE FROM custom_cpi_rates WHERE year = ?1 AND month = ?2",
        params![year, month],
    )?;
    Ok(affected > 0)
}

pub fn get_bond_sync_config(conn: &Connection) -> CustomResult<BondSyncConfig> {
    let row = conn.query_row(
        "SELECT enabled, valuation_mode, asset_id, asset_name, last_synced_at, last_synced_value
         FROM custom_bond_sync_config
         WHERE id = 1",
        [],
        |row| {
            let enabled: i64 = row.get(0)?;
            let valuation_mode: String = row.get(1)?;
            let asset_id: Option<String> = row.get(2)?;
            let asset_name: String = row.get(3)?;
            let last_synced_at: Option<String> = row.get(4)?;
            let last_synced_value: Option<String> = row.get(5)?;
            Ok((
                enabled != 0,
                valuation_mode,
                asset_id,
                asset_name,
                last_synced_at,
                last_synced_value,
            ))
        },
    )?;

    let last_synced_value = row
        .5
        .as_deref()
        .map(|raw| parse_decimal(raw, "last_synced_value"))
        .transpose()?;

    Ok(BondSyncConfig {
        enabled: row.0,
        valuation_mode: BondSyncValuationMode::from_str(&row.1)?,
        asset_id: row.2,
        asset_name: row.3,
        last_synced_at: row.4,
        last_synced_value,
    })
}

pub fn update_bond_sync_config(
    conn: &Connection,
    input: UpdateBondSyncConfigInput,
) -> CustomResult<BondSyncConfig> {
    let current = get_bond_sync_config(conn)?;
    let asset_name = input
        .asset_name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or(current.asset_name);

    conn.execute(
        "UPDATE custom_bond_sync_config
         SET enabled = ?1,
             valuation_mode = ?2,
             asset_name = ?3
         WHERE id = 1",
        params![
            if input.enabled { 1_i64 } else { 0_i64 },
            input.valuation_mode.as_str(),
            asset_name,
        ],
    )?;

    get_bond_sync_config(conn)
}

pub fn record_bond_sync_result(
    conn: &Connection,
    asset_id: &str,
    synced_value: Decimal,
) -> CustomResult<BondSyncConfig> {
    let now = Utc::now().to_rfc3339();
    conn.execute(
        "UPDATE custom_bond_sync_config
         SET asset_id = ?1,
             last_synced_at = ?2,
             last_synced_value = ?3
         WHERE id = 1",
        params![asset_id, now, synced_value.to_string()],
    )?;
    get_bond_sync_config(conn)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::init_schema;
    use rust_decimal_macros::dec;

    #[test]
    fn crud_bonds_and_cpi_and_sync_config_roundtrip() {
        let conn = Connection::open_in_memory().expect("in-memory sqlite");
        init_schema(&conn).expect("init schema");

        // Pre-seeded CPI exists.
        let seeded = list_cpi_rates(&conn).expect("list cpi");
        assert!(seeded.len() >= 60);

        // Create bond.
        let created = create_bond(
            &conn,
            CreateBondInput {
                series: "edo0536".to_string(),
                bond_type: BondType::Edo,
                purchase_date: NaiveDate::from_ymd_opt(2026, 5, 10).expect("valid date"),
                quantity: 50,
                purchase_price_per_bond: dec!(99.90),
                first_year_rate_pct: dec!(6.55),
                margin_pct: dec!(2.00),
                early_redemption_fee_per_bond: dec!(3.00),
                tax_wrapper: TaxWrapper::Ike,
                notes: Some("Rollover IKE".to_string()),
            },
        )
        .expect("create bond");
        assert_eq!(created.series, "EDO0536");
        assert_eq!(created.purchase_price_per_bond, dec!(99.90));

        // Update bond.
        let updated = update_bond(
            &conn,
            &created.id,
            UpdateBondInput {
                series: "EDO0536".to_string(),
                bond_type: BondType::Edo,
                purchase_date: NaiveDate::from_ymd_opt(2026, 5, 10).expect("valid date"),
                quantity: 75,
                purchase_price_per_bond: dec!(99.90),
                first_year_rate_pct: dec!(6.55),
                margin_pct: dec!(2.00),
                early_redemption_fee_per_bond: dec!(3.00),
                tax_wrapper: TaxWrapper::Ike,
                notes: None,
            },
        )
        .expect("update bond")
        .expect("bond exists");
        assert_eq!(updated.quantity, 75);

        // Upsert CPI override.
        let cpi = upsert_cpi_rate(
            &conn,
            UpsertCpiRateInput {
                year: 2026,
                month: 4,
                cpi_yoy_pct: dec!(2.7),
                source: "GUS".to_string(),
            },
        )
        .expect("upsert cpi");
        assert_eq!(cpi.cpi_yoy_pct, dec!(2.7));

        // Update & record sync config.
        let cfg = update_bond_sync_config(
            &conn,
            UpdateBondSyncConfigInput {
                enabled: true,
                valuation_mode: BondSyncValuationMode::NetEarlyRedemption,
                asset_name: Some("Obligacje Skarbowe".to_string()),
            },
        )
        .expect("update sync config");
        assert!(cfg.enabled);
        assert_eq!(cfg.asset_name, "Obligacje Skarbowe");

        let synced =
            record_bond_sync_result(&conn, "asset-123", dec!(7650.25)).expect("record sync");
        assert_eq!(synced.asset_id.as_deref(), Some("asset-123"));
        assert_eq!(synced.last_synced_value, Some(dec!(7650.25)));

        // Delete bond.
        assert!(delete_bond(&conn, &created.id).expect("delete bond"));
        assert!(list_bonds(&conn).expect("list bonds").is_empty());
    }
}
