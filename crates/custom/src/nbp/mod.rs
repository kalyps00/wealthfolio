//! NBP Table A exchange rate client and SQLite cache implementing the Polish
//! PIT D-1 rule (Art. 11a ustawy o PIT): last business day strictly preceding
//! the transaction date, stepping backward across weekends and Polish holidays.

use std::str::FromStr;

use chrono::{Duration, NaiveDate, Utc};
use rusqlite::{params, Connection};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::error::{CustomError, CustomResult};

const MAX_BACKTRACK_DAYS: i64 = 14;
const NBP_API_BASE: &str = "https://api.nbp.pl/api/exchangerates/rates/a";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NbpRate {
    pub currency: String,
    pub effective_date: NaiveDate,
    #[serde(with = "rust_decimal::serde::str")]
    pub mid_rate: Decimal,
    pub table_no: String,
}

#[derive(Debug, Deserialize)]
struct NbpApiResponse {
    rates: Vec<NbpApiRateEntry>,
}

#[derive(Debug, Deserialize)]
struct NbpApiRateEntry {
    no: String,
    #[serde(rename = "effectiveDate")]
    effective_date: String,
    mid: Decimal,
}

pub fn upsert_nbp_rate(conn: &Connection, rate: &NbpRate) -> CustomResult<()> {
    let now = Utc::now().to_rfc3339();
    conn.execute(
        "INSERT INTO custom_nbp_rates (currency, effective_date, mid_rate, table_no, fetched_at)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(currency, effective_date) DO UPDATE SET
           mid_rate = excluded.mid_rate,
           table_no = excluded.table_no,
           fetched_at = excluded.fetched_at",
        params![
            rate.currency.to_uppercase(),
            rate.effective_date.format("%Y-%m-%d").to_string(),
            rate.mid_rate.to_string(),
            rate.table_no,
            now,
        ],
    )?;
    Ok(())
}

pub fn record_d1_lookup(
    conn: &Connection,
    currency: &str,
    tx_date: NaiveDate,
    effective_date: NaiveDate,
) -> CustomResult<()> {
    conn.execute(
        "INSERT INTO custom_nbp_lookup_cache (currency, tx_date, effective_date)
         VALUES (?1, ?2, ?3)
         ON CONFLICT(currency, tx_date) DO UPDATE SET effective_date = excluded.effective_date",
        params![
            currency.to_uppercase(),
            tx_date.format("%Y-%m-%d").to_string(),
            effective_date.format("%Y-%m-%d").to_string(),
        ],
    )?;
    Ok(())
}

/// Resolves the D-1 NBP Table A rate strictly from local SQLite cache (offline).
/// Returns `1.0000` for PLN without touching the database.
pub fn resolve_d1_rate_from_cache(
    conn: &Connection,
    currency: &str,
    tx_date: NaiveDate,
) -> CustomResult<Option<NbpRate>> {
    let code = currency.trim().to_uppercase();
    if code == "PLN" {
        return Ok(Some(NbpRate {
            currency: "PLN".to_string(),
            effective_date: tx_date,
            mid_rate: Decimal::ONE,
            table_no: "PLN".to_string(),
        }));
    }

    let tx_str = tx_date.format("%Y-%m-%d").to_string();
    // 1. Direct tx_date -> effective_date cache hit.
    let cached_eff: Option<String> = conn
        .query_row(
            "SELECT effective_date FROM custom_nbp_lookup_cache
             WHERE currency = ?1 AND tx_date = ?2",
            params![code, tx_str],
            |row| row.get(0),
        )
        .ok();

    if let Some(eff_str) = cached_eff {
        if let Some(rate) = load_rate_exact(conn, &code, &eff_str)? {
            return Ok(Some(rate));
        }
    }

    // 2. Fallback: latest cached published rate strictly before `tx_date` within 14 days.
    let d_minus_1 = (tx_date - Duration::days(1)).format("%Y-%m-%d").to_string();
    let min_date = (tx_date - Duration::days(MAX_BACKTRACK_DAYS))
        .format("%Y-%m-%d")
        .to_string();

    let row: Option<(String, String, String)> = conn
        .query_row(
            "SELECT effective_date, mid_rate, table_no
             FROM custom_nbp_rates
             WHERE currency = ?1 AND effective_date <= ?2 AND effective_date >= ?3
             ORDER BY effective_date DESC
             LIMIT 1",
            params![code, d_minus_1, min_date],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .ok();

    match row {
        Some((eff_str, mid_raw, table_no)) => {
            let effective_date = NaiveDate::parse_from_str(&eff_str, "%Y-%m-%d")
                .map_err(|_| CustomError::Validation(format!("Invalid cached date: {eff_str}")))?;
            let mid_rate = Decimal::from_str(&mid_raw)
                .map_err(|_| CustomError::Validation(format!("Invalid cached rate: {mid_raw}")))?;
            Ok(Some(NbpRate {
                currency: code,
                effective_date,
                mid_rate,
                table_no,
            }))
        }
        None => Ok(None),
    }
}

/// Returns the most recent cached NBP rate for `currency` (used for current
/// PLN mark-to-market in Net Liquidation Value and Q4 Tax-Loss Harvesting).
pub fn get_latest_cached_rate(conn: &Connection, currency: &str) -> CustomResult<Option<NbpRate>> {
    let code = currency.trim().to_uppercase();
    if code == "PLN" {
        return Ok(Some(NbpRate {
            currency: "PLN".to_string(),
            effective_date: Utc::now().date_naive(),
            mid_rate: Decimal::ONE,
            table_no: "PLN".to_string(),
        }));
    }

    let row: Option<(String, String, String)> = conn
        .query_row(
            "SELECT effective_date, mid_rate, table_no
             FROM custom_nbp_rates
             WHERE currency = ?1
             ORDER BY effective_date DESC
             LIMIT 1",
            params![code],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .ok();

    match row {
        Some((eff_str, mid_raw, table_no)) => {
            let effective_date = NaiveDate::parse_from_str(&eff_str, "%Y-%m-%d")
                .map_err(|_| CustomError::Validation(format!("Invalid cached date: {eff_str}")))?;
            let mid_rate = Decimal::from_str(&mid_raw)
                .map_err(|_| CustomError::Validation(format!("Invalid cached rate: {mid_raw}")))?;
            Ok(Some(NbpRate {
                currency: code,
                effective_date,
                mid_rate,
                table_no,
            }))
        }
        None => Ok(None),
    }
}

fn load_rate_exact(
    conn: &Connection,
    currency: &str,
    effective_date: &str,
) -> CustomResult<Option<NbpRate>> {
    let row: Option<(String, String)> = conn
        .query_row(
            "SELECT mid_rate, table_no FROM custom_nbp_rates
             WHERE currency = ?1 AND effective_date = ?2",
            params![currency, effective_date],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .ok();

    match row {
        Some((mid_raw, table_no)) => {
            let eff = NaiveDate::parse_from_str(effective_date, "%Y-%m-%d").map_err(|_| {
                CustomError::Validation(format!("Invalid cached date: {effective_date}"))
            })?;
            let mid_rate = Decimal::from_str(&mid_raw)
                .map_err(|_| CustomError::Validation(format!("Invalid cached rate: {mid_raw}")))?;
            Ok(Some(NbpRate {
                currency: currency.to_string(),
                effective_date: eff,
                mid_rate,
                table_no,
            }))
        }
        None => Ok(None),
    }
}

/// Lists recently cached NBP rates for UI inspection.
pub fn list_cached_nbp_rates(conn: &Connection, limit: usize) -> CustomResult<Vec<NbpRate>> {
    let mut stmt = conn.prepare(
        "SELECT currency, effective_date, mid_rate, table_no
         FROM custom_nbp_rates
         ORDER BY effective_date DESC, currency ASC
         LIMIT ?1",
    )?;
    let rows = stmt.query_map(params![limit as i64], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
        ))
    })?;
    let mut out = Vec::new();
    for r in rows {
        let (currency, eff_str, mid_raw, table_no) = r?;
        let effective_date = NaiveDate::parse_from_str(&eff_str, "%Y-%m-%d")
            .map_err(|_| CustomError::Validation(format!("Invalid cached date: {eff_str}")))?;
        let mid_rate = Decimal::from_str(&mid_raw)
            .map_err(|_| CustomError::Validation(format!("Invalid cached rate: {mid_raw}")))?;
        out.push(NbpRate {
            currency,
            effective_date,
            mid_rate,
            table_no,
        });
    }
    Ok(out)
}

/// Fetches a D-1 NBP Table A rate from `api.nbp.pl`, walking backward day by day
/// across weekends and Polish public holidays (HTTP 404).
pub async fn fetch_nbp_d1_rate_http(
    client: &reqwest::Client,
    currency: &str,
    tx_date: NaiveDate,
) -> CustomResult<NbpRate> {
    let code = currency.trim().to_uppercase();
    if code == "PLN" {
        return Ok(NbpRate {
            currency: "PLN".to_string(),
            effective_date: tx_date,
            mid_rate: Decimal::ONE,
            table_no: "PLN".to_string(),
        });
    }

    let code_lower = code.to_lowercase();
    for offset in 1..=MAX_BACKTRACK_DAYS {
        let probe = tx_date - Duration::days(offset);
        let probe_str = probe.format("%Y-%m-%d").to_string();
        let url = format!("{NBP_API_BASE}/{code_lower}/{probe_str}/?format=json");

        let resp = client
            .get(&url)
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|e| {
                CustomError::External(format!("NBP request failed for {code} {probe_str}: {e}"))
            })?;

        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            continue;
        }
        if !resp.status().is_success() {
            return Err(CustomError::External(format!(
                "NBP returned HTTP {} for {code} {probe_str}",
                resp.status()
            )));
        }

        let body: NbpApiResponse = resp
            .json()
            .await
            .map_err(|e| CustomError::External(format!("Invalid NBP JSON response: {e}")))?;

        if let Some(entry) = body.rates.into_iter().next() {
            let effective_date = NaiveDate::parse_from_str(&entry.effective_date, "%Y-%m-%d")
                .map_err(|_| {
                    CustomError::External(format!(
                        "Invalid NBP effectiveDate: {}",
                        entry.effective_date
                    ))
                })?;
            return Ok(NbpRate {
                currency: code,
                effective_date,
                mid_rate: entry.mid,
                table_no: entry.no,
            });
        }
    }

    Err(CustomError::External(format!(
        "No NBP Table A rate found for {code} within {MAX_BACKTRACK_DAYS} days before {tx_date}"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::init_schema;
    use rust_decimal_macros::dec;

    #[test]
    fn d1_cache_walks_back_over_polish_long_weekend_and_returns_exact_table() {
        let conn = Connection::open_in_memory().expect("in-memory sqlite");
        init_schema(&conn).expect("init schema");

        // Majówka 2025: 2025-05-01 (holiday), 2025-05-02 (Friday bridge), 2025-05-03 (holiday), 2025-05-04 (Sunday).
        // Last NBP table before 2025-05-05 (Monday) is 2025-04-30 (or 2025-05-02 if published).
        let rate = NbpRate {
            currency: "USD".to_string(),
            effective_date: NaiveDate::from_ymd_opt(2025, 4, 30).expect("valid date"),
            mid_rate: dec!(3.7654),
            table_no: "083/A/NBP/2025".to_string(),
        };
        upsert_nbp_rate(&conn, &rate).expect("upsert");

        let tx_date = NaiveDate::from_ymd_opt(2025, 5, 5).expect("valid date");
        let resolved = resolve_d1_rate_from_cache(&conn, "USD", tx_date)
            .expect("resolve")
            .expect("rate found");
        assert_eq!(resolved.effective_date, rate.effective_date);
        assert_eq!(resolved.mid_rate, dec!(3.7654));
        assert_eq!(resolved.table_no, "083/A/NBP/2025");

        // Same-day rate (2025-04-30) MUST NOT be used for a 2025-04-30 transaction (strict D-1!).
        let same_day = NaiveDate::from_ymd_opt(2025, 4, 30).expect("valid date");
        let strict = resolve_d1_rate_from_cache(&conn, "USD", same_day).expect("resolve");
        assert!(strict.is_none());

        // PLN always resolves to 1 without cache.
        let pln = resolve_d1_rate_from_cache(&conn, "PLN", same_day)
            .expect("resolve pln")
            .expect("pln rate");
        assert_eq!(pln.mid_rate, Decimal::ONE);
    }
}
