//! SQLite persistence for `custom_tax_accounts`, `custom_tax_loss_carryforward`,
//! `custom_wht_treaties`, and read-only snapshots from Wealthfolio's existing
//! `accounts`, `activities`, `assets`, and `quotes` tables.

use std::collections::HashMap;
use std::str::FromStr;

use chrono::{NaiveDate, Utc};
use rusqlite::{params, Connection};
use rust_decimal::Decimal;

use super::models::{
    AccountTaxClassification, AccountWrapper, RawAccountRow, RawActivityRow, RawQuoteRow,
    TaxLossCarryforward, UpsertTaxAccountInput, UpsertTaxLossInput, UpsertWhtTreatyInput,
    WealthfolioTaxSnapshot, WhtTreaty,
};
use crate::error::{CustomError, CustomResult};

const DEFAULT_WHT_TREATIES: &[(&str, &str, &str, &str)] = &[
    (
        "US",
        "United States",
        "15.00",
        "W-8BEN treaty cap (15% -> 4% PL top-up)",
    ),
    (
        "IE",
        "Ireland",
        "0.00",
        "UCITS ETF 0% WHT -> 19% PL tax due",
    ),
    (
        "DE",
        "Germany",
        "15.00",
        "26.375% withheld, max 15% creditable in PL",
    ),
    ("FR", "France", "15.00", "Treaty cap 15%"),
    (
        "GB",
        "United Kingdom",
        "0.00",
        "0% WHT on UK ordinary shares -> 19% PL tax due",
    ),
    ("NL", "Netherlands", "15.00", "Treaty cap 15%"),
    (
        "CH",
        "Switzerland",
        "15.00",
        "35% withheld, max 15% creditable in PL",
    ),
    ("CA", "Canada", "15.00", "Treaty cap 15%"),
    ("LU", "Luxembourg", "15.00", "Treaty cap 15%"),
    ("SE", "Sweden", "15.00", "Treaty cap 15%"),
    ("DK", "Denmark", "15.00", "Treaty cap 15%"),
    (
        "PL",
        "Poland",
        "19.00",
        "19% flat tax withheld at source (excluded from PIT-38)",
    ),
];

pub fn seed_default_wht_treaties(conn: &Connection) -> CustomResult<()> {
    let now = Utc::now().to_rfc3339();
    let mut stmt = conn.prepare(
        "INSERT OR IGNORE INTO custom_wht_treaties
         (country_code, country_name, treaty_cap_pct, notes, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for &(code, name, cap, notes) in DEFAULT_WHT_TREATIES {
        stmt.execute(params![code, name, cap, notes, now])?;
    }
    Ok(())
}

pub fn list_tax_accounts(conn: &Connection) -> CustomResult<Vec<AccountTaxClassification>> {
    let mut overrides: HashMap<String, (AccountWrapper, Option<String>)> = HashMap::new();
    let mut stmt =
        conn.prepare("SELECT account_id, tax_wrapper, notes FROM custom_tax_accounts")?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<String>>(2)?,
        ))
    })?;
    for r in rows {
        let (account_id, wrapper_raw, notes) = r?;
        overrides.insert(account_id, (AccountWrapper::from_str(&wrapper_raw)?, notes));
    }

    // If upstream `accounts` table exists, merge with all active accounts so the user sees every account.
    let has_accounts_table: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'accounts')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(false);

    if !has_accounts_table {
        let mut out = Vec::new();
        for (account_id, (tax_wrapper, notes)) in overrides {
            out.push(AccountTaxClassification {
                account_id: account_id.clone(),
                account_name: account_id,
                account_currency: "PLN".to_string(),
                tax_wrapper,
                notes,
            });
        }
        out.sort_by(|a, b| a.account_name.cmp(&b.account_name));
        return Ok(out);
    }

    let mut acc_stmt = conn.prepare(
        "SELECT id, name, currency FROM accounts WHERE is_archived = 0 ORDER BY name ASC",
    )?;
    let acc_rows = acc_stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
        ))
    })?;

    let mut out = Vec::new();
    for r in acc_rows {
        let (id, name, currency) = r?;
        let (tax_wrapper, notes) = overrides
            .remove(&id)
            .unwrap_or((AccountWrapper::Taxable, None));
        out.push(AccountTaxClassification {
            account_id: id,
            account_name: name,
            account_currency: currency,
            tax_wrapper,
            notes,
        });
    }
    Ok(out)
}

pub fn upsert_tax_account(conn: &Connection, input: UpsertTaxAccountInput) -> CustomResult<()> {
    let account_id = input.account_id.trim();
    if account_id.is_empty() {
        return Err(CustomError::Validation("accountId is required".to_string()));
    }
    let now = Utc::now().to_rfc3339();
    let notes = input
        .notes
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    conn.execute(
        "INSERT INTO custom_tax_accounts (account_id, tax_wrapper, notes, updated_at)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(account_id) DO UPDATE SET
           tax_wrapper = excluded.tax_wrapper,
           notes = excluded.notes,
           updated_at = excluded.updated_at",
        params![account_id, input.tax_wrapper.as_str(), notes, now],
    )?;
    Ok(())
}

pub fn list_tax_losses(conn: &Connection) -> CustomResult<Vec<TaxLossCarryforward>> {
    let mut stmt = conn.prepare(
        "SELECT tax_year, original_loss_pln, used_amount_pln, notes, updated_at
         FROM custom_tax_loss_carryforward
         ORDER BY tax_year DESC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i32>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, Option<String>>(3)?,
            r.get::<_, String>(4)?,
        ))
    })?;

    let mut out = Vec::new();
    for r in rows {
        let (tax_year, orig_raw, used_raw, notes, updated_at) = r?;
        let original_loss_pln = Decimal::from_str(&orig_raw)
            .map_err(|_| CustomError::Validation(format!("Invalid loss decimal: {orig_raw}")))?;
        let used_amount_pln = Decimal::from_str(&used_raw)
            .map_err(|_| CustomError::Validation(format!("Invalid used decimal: {used_raw}")))?;
        let remaining_pln = (original_loss_pln - used_amount_pln).max(Decimal::ZERO);
        out.push(TaxLossCarryforward {
            tax_year,
            original_loss_pln,
            used_amount_pln,
            remaining_pln,
            notes,
            updated_at,
        });
    }
    Ok(out)
}

pub fn upsert_tax_loss(
    conn: &Connection,
    input: UpsertTaxLossInput,
) -> CustomResult<TaxLossCarryforward> {
    if !(2000..=2100).contains(&input.tax_year) {
        return Err(CustomError::Validation(
            "Tax year must be between 2000 and 2100".to_string(),
        ));
    }
    if input.original_loss_pln < Decimal::ZERO || input.used_amount_pln < Decimal::ZERO {
        return Err(CustomError::Validation(
            "Loss and used amounts must be non-negative".to_string(),
        ));
    }
    if input.used_amount_pln > input.original_loss_pln {
        return Err(CustomError::Validation(
            "Used amount cannot exceed original loss".to_string(),
        ));
    }

    let now = Utc::now().to_rfc3339();
    let notes = input
        .notes
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    conn.execute(
        "INSERT INTO custom_tax_loss_carryforward
         (tax_year, original_loss_pln, used_amount_pln, notes, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(tax_year) DO UPDATE SET
           original_loss_pln = excluded.original_loss_pln,
           used_amount_pln = excluded.used_amount_pln,
           notes = excluded.notes,
           updated_at = excluded.updated_at",
        params![
            input.tax_year,
            input.original_loss_pln.to_string(),
            input.used_amount_pln.to_string(),
            notes,
            now,
        ],
    )?;

    Ok(TaxLossCarryforward {
        tax_year: input.tax_year,
        original_loss_pln: input.original_loss_pln,
        used_amount_pln: input.used_amount_pln,
        remaining_pln: (input.original_loss_pln - input.used_amount_pln).max(Decimal::ZERO),
        notes,
        updated_at: now,
    })
}

pub fn delete_tax_loss(conn: &Connection, tax_year: i32) -> CustomResult<bool> {
    let affected = conn.execute(
        "DELETE FROM custom_tax_loss_carryforward WHERE tax_year = ?1",
        params![tax_year],
    )?;
    Ok(affected > 0)
}

pub fn list_wht_treaties(conn: &Connection) -> CustomResult<Vec<WhtTreaty>> {
    let mut stmt = conn.prepare(
        "SELECT country_code, country_name, treaty_cap_pct, notes, updated_at
         FROM custom_wht_treaties
         ORDER BY country_code ASC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, Option<String>>(3)?,
            r.get::<_, String>(4)?,
        ))
    })?;

    let mut out = Vec::new();
    for r in rows {
        let (country_code, country_name, cap_raw, notes, updated_at) = r?;
        let treaty_cap_pct = Decimal::from_str(&cap_raw)
            .map_err(|_| CustomError::Validation(format!("Invalid treaty cap: {cap_raw}")))?;
        out.push(WhtTreaty {
            country_code,
            country_name,
            treaty_cap_pct,
            notes,
            updated_at,
        });
    }
    Ok(out)
}

pub fn upsert_wht_treaty(
    conn: &Connection,
    input: UpsertWhtTreatyInput,
) -> CustomResult<WhtTreaty> {
    let code = input.country_code.trim().to_uppercase();
    if code.len() != 2 || !code.chars().all(|c| c.is_ascii_alphabetic()) {
        return Err(CustomError::Validation(
            "Country code must be a 2-letter ISO code (e.g. US, IE, DE)".to_string(),
        ));
    }
    if input.treaty_cap_pct < Decimal::ZERO || input.treaty_cap_pct > Decimal::new(19, 0) {
        return Err(CustomError::Validation(
            "Treaty credit cap must be between 0% and 19%".to_string(),
        ));
    }
    let name = input.country_name.trim().to_string();
    if name.is_empty() {
        return Err(CustomError::Validation(
            "Country name is required".to_string(),
        ));
    }

    let now = Utc::now().to_rfc3339();
    let notes = input
        .notes
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    conn.execute(
        "INSERT INTO custom_wht_treaties (country_code, country_name, treaty_cap_pct, notes, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(country_code) DO UPDATE SET
           country_name = excluded.country_name,
           treaty_cap_pct = excluded.treaty_cap_pct,
           notes = excluded.notes,
           updated_at = excluded.updated_at",
        params![code, name, input.treaty_cap_pct.to_string(), notes, now],
    )?;

    Ok(WhtTreaty {
        country_code: code,
        country_name: name,
        treaty_cap_pct: input.treaty_cap_pct,
        notes,
        updated_at: now,
    })
}

fn parse_opt_decimal(raw: Option<String>) -> Option<Decimal> {
    raw.and_then(|s| Decimal::from_str(s.trim()).ok())
}

fn parse_activity_date(raw: &str) -> Option<NaiveDate> {
    let trimmed = raw.trim();
    if trimmed.len() >= 10 {
        NaiveDate::parse_from_str(&trimmed[0..10], "%Y-%m-%d").ok()
    } else {
        None
    }
}

/// Loads a read-only snapshot from Wealthfolio's existing `accounts`, `activities`,
/// `assets`, and `quotes` tables (gracefully returning empty lists if called on a
/// standalone test DB without upstream tables).
pub fn load_wealthfolio_tax_snapshot(conn: &Connection) -> CustomResult<WealthfolioTaxSnapshot> {
    let has_upstream: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'activities')",
            [],
            |r| r.get(0),
        )
        .unwrap_or(false);
    if !has_upstream {
        return Ok(WealthfolioTaxSnapshot::default());
    }

    let mut accounts = Vec::new();
    {
        let mut stmt =
            conn.prepare("SELECT id, name, currency FROM accounts WHERE is_archived = 0")?;
        let rows = stmt.query_map([], |r| {
            Ok(RawAccountRow {
                id: r.get(0)?,
                name: r.get(1)?,
                currency: r.get(2)?,
            })
        })?;
        for r in rows {
            accounts.push(r?);
        }
    }

    let mut activities = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT act.id, act.account_id, act.asset_id,
                    COALESCE(a.instrument_symbol, a.display_code, a.name, '') AS symbol,
                    COALESCE(act.activity_type_override, act.activity_type) AS effective_type,
                    act.activity_date, act.quantity, act.unit_price, act.amount,
                    act.fee, act.tax, act.currency, act.notes, act.metadata
             FROM activities act
             LEFT JOIN assets a ON a.id = act.asset_id
             WHERE COALESCE(act.status, 'ACTIVE') != 'DRAFT'
             ORDER BY act.activity_date ASC, act.created_at ASC, act.id ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, Option<String>>(6)?,
                r.get::<_, Option<String>>(7)?,
                r.get::<_, Option<String>>(8)?,
                r.get::<_, Option<String>>(9)?,
                r.get::<_, Option<String>>(10)?,
                r.get::<_, String>(11)?,
                r.get::<_, Option<String>>(12)?,
                r.get::<_, Option<String>>(13)?,
            ))
        })?;
        for r in rows {
            let (
                id,
                account_id,
                asset_id,
                symbol,
                activity_type,
                date_raw,
                qty_raw,
                price_raw,
                amount_raw,
                fee_raw,
                tax_raw,
                currency,
                notes,
                metadata_json,
            ) = r?;
            if let Some(date) = parse_activity_date(&date_raw) {
                activities.push(RawActivityRow {
                    id,
                    account_id,
                    asset_id,
                    symbol,
                    activity_type: activity_type.to_uppercase(),
                    date,
                    quantity: parse_opt_decimal(qty_raw),
                    unit_price: parse_opt_decimal(price_raw),
                    amount: parse_opt_decimal(amount_raw),
                    fee: parse_opt_decimal(fee_raw),
                    tax: parse_opt_decimal(tax_raw),
                    currency: currency.to_uppercase(),
                    notes,
                    metadata_json,
                });
            }
        }
    }

    let mut latest_quotes = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT q.asset_id,
                    COALESCE(a.instrument_symbol, a.display_code, a.name, '') AS symbol,
                    q.close, q.currency
             FROM quotes q
             INNER JOIN (
                 SELECT asset_id, MAX(day) AS max_day
                 FROM quotes
                 GROUP BY asset_id
             ) latest ON q.asset_id = latest.asset_id AND q.day = latest.max_day
             LEFT JOIN assets a ON a.id = q.asset_id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?;
        for r in rows {
            let (asset_id, symbol, close_raw, currency) = r?;
            if let Ok(close_price) = Decimal::from_str(close_raw.trim()) {
                latest_quotes.push(RawQuoteRow {
                    asset_id,
                    symbol,
                    close_price,
                    currency: currency.to_uppercase(),
                });
            }
        }
    }

    Ok(WealthfolioTaxSnapshot {
        accounts,
        activities,
        latest_quotes,
    })
}
