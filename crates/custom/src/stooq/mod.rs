//! Optional Stooq CSV quote fallback for GPW / NewConnect / Beta ETF (`.WA`)
//! symbols when Yahoo Finance lacks coverage.
//!
//! Architectural invariant: when `custom_stooq_config.enabled == false`, zero
//! network requests are ever made to `stooq.com`.

use std::str::FromStr;

use chrono::{NaiveDate, Utc};
use rusqlite::{params, Connection};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::error::{CustomError, CustomResult};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StooqConfig {
    pub enabled: bool,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StooqQuote {
    pub symbol: String,
    pub stooq_symbol: String,
    pub quote_date: NaiveDate,
    #[serde(with = "rust_decimal::serde::str")]
    pub close_price: Decimal,
    pub currency: String,
    pub fetched_at: String,
}

/// Converts a Wealthfolio GPW symbol (e.g. `CDR.WA`, `PKO.PL`, `ETFSP500.WA`)
/// to Stooq's lowercase format (`cdr.pl`, `pko.pl`, `etfsp500.pl`).
pub fn normalize_to_stooq_symbol(symbol: &str) -> String {
    let lower = symbol.trim().to_lowercase();
    if let Some(base) = lower.strip_suffix(".wa") {
        return format!("{base}.pl");
    }
    if lower.ends_with(".pl") {
        return lower;
    }
    format!("{lower}.pl")
}

/// Parses Stooq's single-row CSV output (`Symbol,Date,Time,Open,High,Low,Close,Volume`).
pub fn parse_stooq_csv(
    original_symbol: &str,
    stooq_symbol: &str,
    csv_text: &str,
) -> CustomResult<StooqQuote> {
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(true)
        .flexible(true)
        .from_reader(csv_text.as_bytes());

    let record = reader
        .records()
        .next()
        .ok_or_else(|| CustomError::External(format!("Empty Stooq response for {stooq_symbol}")))?
        .map_err(|e| CustomError::External(format!("Invalid Stooq CSV: {e}")))?;

    let date_raw = record.get(1).unwrap_or("").trim();
    let close_raw = record.get(6).unwrap_or("").trim();
    if date_raw.eq_ignore_ascii_case("N/D") || close_raw.eq_ignore_ascii_case("N/D") {
        return Err(CustomError::External(format!(
            "Stooq returned N/D for {stooq_symbol}"
        )));
    }

    let quote_date = NaiveDate::parse_from_str(date_raw, "%Y-%m-%d")
        .map_err(|_| CustomError::External(format!("Invalid Stooq date: {date_raw}")))?;
    let close_price = Decimal::from_str(close_raw)
        .map_err(|_| CustomError::External(format!("Invalid Stooq close price: {close_raw}")))?;

    Ok(StooqQuote {
        symbol: original_symbol.trim().to_uppercase(),
        stooq_symbol: stooq_symbol.to_string(),
        quote_date,
        close_price,
        currency: "PLN".to_string(),
        fetched_at: Utc::now().to_rfc3339(),
    })
}

pub fn get_stooq_config(conn: &Connection) -> CustomResult<StooqConfig> {
    let (enabled, updated_at): (i64, String) = conn.query_row(
        "SELECT enabled, updated_at FROM custom_stooq_config WHERE id = 1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok(StooqConfig {
        enabled: enabled != 0,
        updated_at,
    })
}

pub fn set_stooq_enabled(conn: &Connection, enabled: bool) -> CustomResult<StooqConfig> {
    let now = Utc::now().to_rfc3339();
    conn.execute(
        "UPDATE custom_stooq_config SET enabled = ?1, updated_at = ?2 WHERE id = 1",
        params![if enabled { 1_i64 } else { 0_i64 }, now],
    )?;
    get_stooq_config(conn)
}

pub fn upsert_stooq_quote(conn: &Connection, quote: &StooqQuote) -> CustomResult<()> {
    conn.execute(
        "INSERT INTO custom_stooq_cache (symbol, stooq_symbol, quote_date, close_price, currency, fetched_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(symbol) DO UPDATE SET
           stooq_symbol = excluded.stooq_symbol,
           quote_date = excluded.quote_date,
           close_price = excluded.close_price,
           currency = excluded.currency,
           fetched_at = excluded.fetched_at",
        params![
            quote.symbol,
            quote.stooq_symbol,
            quote.quote_date.format("%Y-%m-%d").to_string(),
            quote.close_price.to_string(),
            quote.currency,
            quote.fetched_at,
        ],
    )?;
    Ok(())
}

pub fn list_stooq_cache(conn: &Connection) -> CustomResult<Vec<StooqQuote>> {
    let mut stmt = conn.prepare(
        "SELECT symbol, stooq_symbol, quote_date, close_price, currency, fetched_at
         FROM custom_stooq_cache
         ORDER BY symbol ASC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, String>(5)?,
        ))
    })?;
    let mut out = Vec::new();
    for r in rows {
        let (symbol, stooq_symbol, date_raw, close_raw, currency, fetched_at) = r?;
        let quote_date = NaiveDate::parse_from_str(&date_raw, "%Y-%m-%d").map_err(|_| {
            CustomError::Validation(format!("Invalid Stooq cache date: {date_raw}"))
        })?;
        let close_price = Decimal::from_str(&close_raw).map_err(|_| {
            CustomError::Validation(format!("Invalid Stooq cache price: {close_raw}"))
        })?;
        out.push(StooqQuote {
            symbol,
            stooq_symbol,
            quote_date,
            close_price,
            currency,
            fetched_at,
        });
    }
    Ok(out)
}

/// Fetches a live GPW quote from Stooq CSV endpoint only when `enabled == true`.
pub async fn fetch_stooq_quote_if_enabled(
    client: &reqwest::Client,
    enabled: bool,
    symbol: &str,
) -> CustomResult<Option<StooqQuote>> {
    if !enabled {
        return Ok(None);
    }
    let stooq_symbol = normalize_to_stooq_symbol(symbol);
    let url = format!("https://stooq.com/q/l/?s={stooq_symbol}&f=sd2t2ohlcv&h&e=csv");
    let resp = client.get(&url).send().await.map_err(|e| {
        CustomError::External(format!("Stooq request failed for {stooq_symbol}: {e}"))
    })?;

    if !resp.status().is_success() {
        return Err(CustomError::External(format!(
            "Stooq returned HTTP {} for {stooq_symbol}",
            resp.status()
        )));
    }
    let text = resp
        .text()
        .await
        .map_err(|e| CustomError::External(format!("Failed reading Stooq body: {e}")))?;
    let quote = parse_stooq_csv(symbol, &stooq_symbol, &text)?;
    Ok(Some(quote))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;

    #[test]
    fn parses_stooq_csv_and_normalizes_gpw_symbols() {
        assert_eq!(normalize_to_stooq_symbol("CDR.WA"), "cdr.pl");
        assert_eq!(normalize_to_stooq_symbol("ETFSP500.WA"), "etfsp500.pl");

        let csv = "Symbol,Date,Time,Open,High,Low,Close,Volume\nCDR.PL,2025-12-10,17:00:00,192.00,195.50,191.20,194.80,312400\n";
        let quote = parse_stooq_csv("CDR.WA", "cdr.pl", csv).expect("parse stooq");
        assert_eq!(quote.symbol, "CDR.WA");
        assert_eq!(quote.close_price, dec!(194.80));
        assert_eq!(
            quote.quote_date,
            NaiveDate::from_ymd_opt(2025, 12, 10).expect("valid date")
        );
    }

    #[test]
    fn rejects_nd_quote() {
        let csv =
            "Symbol,Date,Time,Open,High,Low,Close,Volume\nBAD.PL,N/D,N/D,N/D,N/D,N/D,N/D,N/D\n";
        assert!(parse_stooq_csv("BAD.WA", "bad.pl", csv).is_err());
    }
}
